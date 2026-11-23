//! VOX AI-7 (fence gates). A VOX villager on a walk passes closed fence gates: its path search treats them as open (`Navigation::can_pass_gates`), the walker
//! opens a gate one or two cells before it and the gate is closed again behind the villager that opened it (the opener, never a bystander) once it is a
//! cell past, and never on a mob standing in the gateway, so a pen or a field behind a gate needs no door or open side and no animal gets out. A villager
//! whose goal ends inside a fence keeps the ability until it is outside (`vox_gate_pass_tick`). Vanilla mobs and a world with the overhaul off never see
//! any of it.

use super::*;
use super::super::ai::Navigation;
use std::collections::HashSet;

/// Squared horizontal reach for opening, as `LongDoorInteract`'s 1.5.
const OPEN_REACH_SQ: f64 = 2.25;
/// The opener is past the gate once it is this far (blocks, along the way through) from the gate's centre on the other side.
const PASSED_AT: f64 = 1.0;
/// An opener this far from the gate (blocks, any side) has left it (a walk that turned back).
const LEFT_AT: f64 = 3.0;
/// The longest a gate waits for its opener (ticks): a stuck or abandoned walk.
const OPEN_MAX: i64 = 600;
/// The longest a gate that is due to close waits for a mob in its gateway (ticks).
const CLOSE_WAIT: i64 = 200;
/// The close check runs every this many ticks.
const CHECK_EVERY: i64 = 5;
/// The enclosure search (a villager inside a fence) visits at most this many cells; a bigger space is "outside".
const ENCLOSURE_CELLS: usize = 200;
/// The enclosure of a villager that cannot pass gates is looked at every this many ticks (one that can: every `PASS_EVERY`).
const LOOK_EVERY: i64 = 100;
const PASS_EVERY: i64 = 10;

/// A fence gate a villager opened.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenGate {
    pub pos: (i32, i32, i32),
    /// The tick it was opened.
    pub since: i64,
    /// The villager that opened it (entity id).
    pub opener: u64,
    /// Which side of the gate (along the way through) the opener stood on when it opened it: -1, 0 (in the gate) or 1.
    pub side: i8,
    /// The tick the gate was first due to close (its opener is past it); it then waits for the gateway to clear.
    pub due: Option<i64>,
}

impl OpenGate {
    pub fn new(pos: (i32, i32, i32), since: i64, opener: u64, side: i8) -> Self {
        Self { pos, since, opener, side, due: None }
    }
}

/// Whether the way through a gate with this metadata runs along z (the panel along x: directions 0 and 2).
fn through_z(meta: i32) -> bool {
    meta & 1 == 0
}

impl World {
    /// One tick of a walking VOX villager: opens a closed gate among the next two nodes of its path.
    pub(in crate::world) fn vox_gate_walk(&mut self, e: &EntityBase, nav: &Navigation) {
        if !nav.can_pass_gates {
            return;
        }
        let Some(p) = nav.path.as_ref().filter(|p| !p.is_done()) else { return };
        let n = (p.current + 2).min(p.len());
        for &(nx, ny, nz) in &p.nodes[p.current.min(n)..n] {
            let (dx, dz) = (nx as f64 + 0.5 - e.x, nz as f64 + 0.5 - e.z);
            if dx * dx + dz * dz > OPEN_REACH_SQ || self.get_block(nx, ny, nz) != 107 {
                continue;
            }
            let m = self.get_block_metadata(nx, ny, nz);
            if m & 4 == 0 {
                self.set_block_metadata(nx, ny, nz, m | 4, 2);
                self.villager_door_sound(nx, ny, nz, true);
                let now = self.time;
                // (the villager's side of the gate: the gate's centre seen from the villager is the other way)
                let d = if through_z(m) { -dz } else { -dx };
                let side = if d.abs() < 0.3 { 0 } else if d > 0.0 { 1 } else { -1 };
                if let Some(v) = self.vox.as_mut() {
                    v.rt.gates.push(OpenGate::new((nx, ny, nz), now, e.id, side));
                }
            }
        }
    }

    /// Whether a mob or a player stands in the gate's cell.
    fn vox_gateway_busy(&self, (x, y, z): (i32, i32, i32)) -> bool {
        let b = Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0);
        !self.entities_in_box_of_by(None, &b, section_class::MOB | section_class::PLAYER, |_| true).is_empty()
    }

    /// Whether the opener of a gate is past it (a cell beyond on the other side, or away from it), gone, or took too long.
    fn vox_gate_passed(&self, g: &OpenGate, meta: i32, now: i64) -> bool {
        if now - g.since >= OPEN_MAX {
            return true;
        }
        let Some(o) = self.entity_map.get(&g.opener) else { return true };
        let o = o.base();
        let (dx, dz) = (o.x - (g.pos.0 as f64 + 0.5), o.z - (g.pos.2 as f64 + 0.5));
        if dx * dx + dz * dz > LEFT_AT * LEFT_AT || (o.y - g.pos.1 as f64).abs() > 3.0 {
            return true;
        }
        let d = if through_z(meta) { dz } else { dx };
        d.abs() >= PASSED_AT && (g.side == 0 || (d > 0.0) != (g.side > 0))
    }

    /// Closes the gates the villagers opened once the villager that opened each is past it and the gateway is free of mobs (every `CHECK_EVERY` ticks; a
    /// gate whose chunk is unloaded waits for it).
    pub(in crate::world) fn vox_gates_close(&mut self) {
        if self.time % CHECK_EVERY != 0 {
            return;
        }
        self.vox_gates_close_where(false, |_| true);
    }

    /// The gates of the list that `pick` accepts, closed: `force` skips the wait for the opener and the gateway (a save).
    fn vox_gates_close_where(&mut self, force: bool, pick: impl Fn(&OpenGate) -> bool) {
        let gates = match self.vox.as_mut() {
            Some(v) if !v.rt.gates.is_empty() => std::mem::take(&mut v.rt.gates),
            _ => return,
        };
        let now = self.time;
        let mut keep = Vec::new();
        for mut g in gates {
            let (x, y, z) = g.pos;
            if !pick(&g) || self.chunks.get(&(x >> 4, z >> 4)).is_none() {
                keep.push(g);
                continue;
            }
            if self.get_block(x, y, z) != 107 {
                continue;
            }
            let m = self.get_block_metadata(x, y, z);
            if m & 4 == 0 {
                continue;
            }
            if !force {
                if !self.vox_gate_passed(&g, m, now) {
                    keep.push(g);
                    continue;
                }
                let due = *g.due.get_or_insert(now);
                if now - due < CLOSE_WAIT && self.vox_gateway_busy(g.pos) {
                    keep.push(g);
                    continue;
                }
            }
            self.set_block_metadata(x, y, z, m & !4, 2);
            self.villager_door_sound(x, y, z, false);
        }
        if let Some(v) = self.vox.as_mut() {
            keep.append(&mut v.rt.gates);
            v.rt.gates = keep;
        }
    }

    /// The chunk's gates are closed before it is written (an unload): an open gate would stay open for good after a load, nobody keeps the list.
    pub(in crate::world) fn vox_gates_close_in_chunk(&mut self, cx: i32, cz: i32) {
        if self.vox.as_ref().is_some_and(|v| !v.rt.gates.is_empty()) {
            self.vox_gates_close_where(true, |g| g.pos.0 >> 4 == cx && g.pos.2 >> 4 == cz);
        }
    }

    /// A save of the world: every gate on the list is closed before the chunks are written. `force` (a shutdown or `save-all`) also closes one a mob
    /// stands in; an autosave leaves such a gate on the list (it closes with the next check or save).
    pub(in crate::world) fn vox_gates_close_for_save(&mut self, force: bool) {
        if !self.vox.as_ref().is_some_and(|v| !v.rt.gates.is_empty()) {
            return;
        }
        let busy: HashSet<(i32, i32, i32)> = if force {
            HashSet::new()
        } else {
            let pos: Vec<_> = self.vox.as_ref().map(|v| v.rt.gates.iter().map(|g| g.pos).collect()).unwrap_or_default();
            pos.into_iter().filter(|&p| self.vox_gateway_busy(p)).collect()
        };
        self.vox_gates_close_where(true, |g| !busy.contains(&g.pos));
    }

    /// The gate ability of a VOX villager outside its schedule goal (every tick of the villager): it keeps it while it stands inside a fence that has a gate,
    /// so it walks out (also in vanilla wander); outside one it is dropped. A villager inside a fence after a load gets it too.
    pub(in crate::world) fn vox_gate_pass_tick(&mut self, e: &EntityBase, nav: &mut Navigation, errand: bool) {
        if errand {
            // (the goal's own tick opens the gates)
            return;
        }
        let every = if nav.can_pass_gates { PASS_EVERY } else { LOOK_EVERY };
        if (self.time + (e.id % 1024) as i64) % every == 0 {
            nav.can_pass_gates = self.vox_inside_gated_fence(e);
        }
        if nav.can_pass_gates {
            self.vox_gate_walk(e, nav);
        }
    }

    /// Whether the villager's cell lies in a closed space of at most `ENCLOSURE_CELLS` cells (doors count as open) that has a closed fence gate in its wall.
    pub(in crate::world) fn vox_inside_gated_fence(&mut self, e: &EntityBase) -> bool {
        let start = (floor_d(e.x), floor_d(e.shape.min_y + 0.5), floor_d(e.z));
        // (SRV-ENT-PERF: only `contains` / `insert` / `len` are used, so the hasher is free: the position hasher, not SipHash)
        let mut seen: crate::pos_hash::PosSet<(i32, i32, i32)> = crate::pos_hash::PosSet::default();
        seen.reserve(ENCLOSURE_CELLS + 1);
        let mut stack = vec![start];
        seen.insert(start);
        let mut gate = false;
        while let Some((x, y, z)) = stack.pop() {
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (nx, nz) = (x + dx, z + dz);
                // (a column that is not loaded is not read, it would be loaded: the space is not known to be closed)
                if !self.chunks.contains_key(&(nx >> 4, nz >> 4)) {
                    return false;
                }
                // (a closed gate is a wall of the space)
                if self.get_block(nx, y, nz) == 107 && self.get_block_metadata(nx, y, nz) & 4 == 0 {
                    gate = true;
                    continue;
                }
                for ny in [y, y + 1, y - 1] {
                    if seen.contains(&(nx, ny, nz)) || !self.vox_cell_stand(nx, ny, nz) {
                        continue;
                    }
                    // (a step up needs room above the cell it starts from)
                    if ny == y + 1 && !self.vox_cell_pass(x, y + 2, z) {
                        continue;
                    }
                    if seen.len() >= ENCLOSURE_CELLS {
                        return false;
                    }
                    seen.insert((nx, ny, nz));
                    stack.push((nx, ny, nz));
                    break;
                }
            }
        }
        gate
    }

    /// A cell a villager can stand in: feet and head free, something under it.
    pub(super) fn vox_cell_stand(&mut self, x: i32, y: i32, z: i32) -> bool {
        // (a fence, a wall or a gate is 1.5 high: nobody steps up onto it)
        self.vox_cell_pass(x, y, z) && self.vox_cell_pass(x, y + 1, z) && !self.vox_cell_pass(x, y - 1, z) && !matches!(self.get_block(x, y - 1, z), 85 | 107 | 113 | 139)
    }

    /// A cell a villager passes through (air, a door, an open gate, plants...); a fence, a wall, a closed gate and anything solid does not let it.
    pub(super) fn vox_cell_pass(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        // (the answer of every id but the fence gate is a function of the id: a table of the first 256)
        match pass_class(id) {
            PASS_YES => true,
            PASS_NO => false,
            _ => id == 107 && self.get_block_metadata(x, y, z) & 4 != 0,
        }
    }
}

const PASS_YES: u8 = 0;
const PASS_NO: u8 = 1;
/// A fence gate (107): open when its metadata says so.
const PASS_GATE: u8 = 2;

/// The rule of `vox_cell_pass` for a block id (the gate's metadata aside): air, a door and what does not block movement pass; a fence, a wall, a closed
/// gate and anything solid do not; an id this build does not know passes.
fn pass_class(id: i32) -> u8 {
    static TABLE: std::sync::OnceLock<[u8; 256]> = std::sync::OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [PASS_YES; 256];
        for id in 1..256i32 {
            t[id as usize] = if id == 64 {
                PASS_YES
            } else if id == 107 {
                PASS_GATE
            } else if matches!(id, 85 | 113 | 139) {
                PASS_NO
            } else {
                crate::block::by_id(id).map_or(PASS_YES, |b| if b.material.props().blocks_movement { PASS_NO } else { PASS_YES })
            };
        }
        t
    });
    if id <= 0 {
        return PASS_YES;
    }
    match t.get(id as usize) {
        Some(&c) => c,
        None => crate::block::by_id(id).map_or(PASS_YES, |b| if b.material.props().blocks_movement { PASS_NO } else { PASS_YES }),
    }
}
