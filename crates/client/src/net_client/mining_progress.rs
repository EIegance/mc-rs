//! `WorldRenderer.miningProgress`: the blocks being broken, by the id of the entity breaking them (`updateBlockMiningProgress`, fed by the
//! client's own `ClientPlayerInteractionManager` at once and by the server's `BlockMiningProgressPacket` (55) for the other players), and
//! what `renderMiningProgress` draws from it: the crack overlay of each.

use std::cell::RefCell;
use std::collections::HashMap;

/// `BlockMiningProgress`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    pos: (i32, i32, i32),
    progress: i32,
    last_update_tick: i32,
}

#[derive(Debug, Default)]
pub struct MiningProgress {
    /// `WorldRenderer.ticks`.
    ticks: i32,
    /// (`renderMiningProgress` drops the entries out of range while it draws: through a shared reference)
    map: RefCell<HashMap<i32, Entry>>,
}

impl MiningProgress {
    /// `WorldRenderer.updateBlockMiningProgress(id, x, y, z, progress)`: 0..=9 sets the entity's crack (a new entry when it moved to
    /// another block), anything else removes the entity's.
    pub fn update(&mut self, id: i32, pos: (i32, i32, i32), progress: i32) {
        let mut map = self.map.borrow_mut();
        if (0..10).contains(&progress) {
            let e = map.entry(id).or_insert(Entry { pos, progress: 0, last_update_tick: 0 });
            if e.pos != pos {
                *e = Entry { pos, progress: 0, last_update_tick: 0 };
            }
            // (`BlockMiningProgress.setProgress` caps at 10, out of reach here)
            e.progress = progress;
            e.last_update_tick = self.ticks;
        } else {
            map.remove(&id);
        }
    }

    /// `WorldRenderer.tick`: every 20th tick the entries not updated for more than 400 ticks go.
    pub fn tick(&mut self) {
        self.ticks = self.ticks.wrapping_add(1);
        if self.ticks % 20 == 0 {
            let now = self.ticks;
            self.map.get_mut().retain(|_, e| now - e.last_update_tick <= 400);
        }
    }

    #[cfg(test)]
    /// The crack of the entity `id`, as (block, stage).
    pub fn of(&self, id: i32) -> Option<((i32, i32, i32), i32)> {
        self.map.borrow().get(&id).map(|e| (e.pos, e.progress))
    }

    /// `renderMiningProgress`: the cracks to draw for a camera at `cam`; an entry more than 32 blocks away is removed for good.
    pub fn visible(&self, cam: (f64, f64, f64)) -> Vec<((i32, i32, i32), i32)> {
        let mut out = Vec::new();
        self.map.borrow_mut().retain(|_, e| {
            let (dx, dy, dz) = (e.pos.0 as f64 - cam.0, e.pos.1 as f64 - cam.1, e.pos.2 as f64 - cam.2);
            if dx * dx + dy * dy + dz * dz > 1024.0 {
                false
            } else {
                out.push((e.pos, e.progress));
                true
            }
        });
        out
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.map.borrow().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_entity_has_one_crack_and_a_stage_outside_0_9_removes_it() {
        let mut m = MiningProgress::default();
        m.update(7, (1, 2, 3), 4);
        m.update(8, (1, 2, 3), 0);
        assert_eq!(m.of(7), Some(((1, 2, 3), 4)));
        m.update(7, (5, 2, 3), 6);
        assert_eq!(m.of(7), Some(((5, 2, 3), 6)), "moved to another block");
        assert_eq!(m.len(), 2);
        m.update(7, (5, 2, 3), -1);
        assert_eq!(m.of(7), None);
        m.update(8, (1, 2, 3), 10);
        assert_eq!(m.len(), 0, "10 is no stage");
    }

    #[test]
    fn a_crack_nobody_updates_goes_after_400_ticks_and_one_out_of_range_when_drawn() {
        let mut m = MiningProgress::default();
        m.update(7, (1, 2, 3), 4);
        for _ in 0..400 {
            m.tick();
        }
        assert_eq!(m.len(), 1, "400 ticks old is kept");
        for _ in 0..20 {
            m.tick();
        }
        assert_eq!(m.len(), 0);
        m.update(1, (0, 0, 0), 2);
        m.update(2, (40, 0, 0), 2);
        assert_eq!(m.visible((0.0, 0.0, 0.0)), vec![((0, 0, 0), 2)]);
        assert_eq!(m.len(), 1, "the far one was dropped");
    }
}
