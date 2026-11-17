//! VOX AI-7 (fence gates). A VOX villager on a walk passes closed fence gates: its path search treats them as open (`Navigation::can_pass_gates`), the walker
//! opens a gate one or two cells before it and the gate is closed again as soon as no villager is at it (or after `OPEN_MAX` ticks), so a pen or a field
//! behind a gate needs no door or open side and no animal gets out. Vanilla mobs and a world with the overhaul off never see any of it.

use super::*;
use super::super::ai::Navigation;

/// Squared horizontal reach for opening, as `LongDoorInteract`'s 1.5.
const OPEN_REACH_SQ: f64 = 2.25;
/// A villager within this (blocks) of the gate's centre keeps it open.
const KEEP_OPEN: f64 = 1.6;
/// The longest a gate stays open (ticks), whoever stands in it.
const OPEN_MAX: i64 = 100;
/// The close check runs every this many ticks.
const CHECK_EVERY: i64 = 5;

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
                self.do_event(None, 1003, nx, ny, nz, 0);
                let now = self.time;
                if let Some(v) = self.vox.as_mut() {
                    v.rt.gates.push((nx, ny, nz, now));
                }
            }
        }
    }

    /// Closes the gates the villagers opened once nobody is at them (every `CHECK_EVERY` ticks; a gate whose chunk is unloaded waits for it).
    pub(in crate::world) fn vox_gates_close(&mut self) {
        if self.time % CHECK_EVERY != 0 {
            return;
        }
        let gates = match self.vox.as_mut() {
            Some(v) if !v.rt.gates.is_empty() => std::mem::take(&mut v.rt.gates),
            _ => return,
        };
        let now = self.time;
        let mut keep = Vec::new();
        for g in gates {
            let (x, y, z, since) = g;
            if self.chunks.get(&(x >> 4, z >> 4)).is_none() {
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
            let near = !self.vox_villagers_near(x as f64 + 0.5, y as f64, z as f64 + 0.5, KEEP_OPEN, 1.5).is_empty();
            if near && now - since < OPEN_MAX {
                keep.push(g);
                continue;
            }
            self.set_block_metadata(x, y, z, m & !4, 2);
            self.do_event(None, 1003, x, y, z, 0);
        }
        if let Some(v) = self.vox.as_mut() {
            keep.append(&mut v.rt.gates);
            v.rt.gates = keep;
        }
    }
}
