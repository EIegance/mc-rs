//! Observers (`bp_observer`, BP-13; id 203, `crate::bp_ext::blocks::OBSERVER`; PLAN.md item 28, modern 1.11+ behaviour).
//!
//! An observer's metadata is its facing `f` (0..=5, the piston's numbering: down, up, north, south, west, east) - the side it **watches** - and bit 8, set
//! while it is pulsing. The player places it facing away (the way the player looks; the red output side is towards the player).
//!
//! - **Detection**: any change of the block id or the metadata at the cell in front of an observer (modern: a shape update from that side) schedules the
//!   observer's tick in 2 game ticks - unless it is pulsing already or has a tick waiting (the schedule list de-duplicates by cell and block). Every
//!   write of a cell goes through [`World::observers_saw`], called by `set_block_with_metadata` / `set_block_metadata` whatever their flags, so crop growth,
//!   wire levels, fluid levels, doors, pistons, ... all count, and so does another observer switching (chains and clocks).
//! - **Pulse**: the tick turns the observer on (flags 2: the clients get the block change) and schedules the next tick 2 ticks later, which turns it off.
//!   Each switch tells the block behind it and that block's neighbours (`ObserverBlock.updateNeighborsInFront`). While on it gives 15 out of its back,
//!   strong (`block_signal` 203), like a repeater's output.
//! - **No cost without observers**: [`World::bp_observer_chunks`] holds the loaded chunks that have an observer (filled when one is placed and when a chunk
//!   with one is loaded; emptied by the chunk's unload). With it empty the hook is a single test; with observers around it reads only the six cells that
//!   could hold one next to the change, and only those in an indexed chunk.
//! - The index reads every section in memory: the core sections and the parsed extension bands (y < 0 and y >= 256). A band that is still a saved
//!   blob is parsed when something uses it (a write or a read there, a player near it), and [`World::bp_index_chunk`] then indexes the chunk.
//!   Not indexed: an observer at y 256 or y -1 that watches a core cell while its band sleeps (the core write does not parse the band).
//! - A client's world does none of it (it gets the metadata through block changes).

use super::*;
use crate::bp_ext::blocks::OBSERVER;

/// The step of facing `f` (the same numbering as `update_neighbors_except`'s `dir`).
const STEP: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];
/// Game ticks from the change to the pulse, and the length of the pulse (modern: `scheduleTick(pos, this, 2)` both ways).
pub const OBSERVER_DELAY: i32 = 2;

impl World {
    /// Whether a chunk read from disk holds an observer (a byte scan of the sections' low id bytes; ids that merely share the low byte only cost an
    /// index entry).
    pub(super) fn chunk_has_observer(c: &Chunk) -> bool {
        c.sections.iter().flatten().any(|s| s.blocks.contains(&(OBSERVER as u8)))
            || c.ext.as_ref().is_some_and(|e| e.sections().any(|(_, s)| s.blocks.contains(&(OBSERVER as u8))))
    }

    /// A chunk whose band was just parsed joins the index when that band (or any loaded section) holds an observer.
    pub(super) fn bp_index_chunk(&mut self, cx: i32, cz: i32) {
        if !self.is_multiplayer && self.chunks.get(&(cx, cz)).is_some_and(Self::chunk_has_observer) {
            self.bp_observer_chunks.insert((cx, cz));
        }
    }

    /// The hook of every block or metadata change at `(x, y, z)`: the observers that watch the cell hear of it.
    #[inline(always)]
    pub(super) fn observers_saw(&mut self, x: i32, y: i32, z: i32) {
        // VOX: the point-of-interest index follows the change
        self.vox_poi_hook(x, y, z);
        if self.bp_observer_chunks.is_empty() {
            return;
        }
        self.observers_saw_slow(x, y, z);
    }

    #[inline(never)]
    fn observers_saw_slow(&mut self, x: i32, y: i32, z: i32) {
        // (a client's world and the worldgen features' quiet writes tell nobody, like the neighbour updates)
        if self.is_multiplayer || self.quiet_neighbors {
            return;
        }
        for (f, (dx, dy, dz)) in STEP.iter().enumerate() {
            // an observer facing `f` at `o` watches `o + step(f)`, which is this cell
            let (ox, oy, oz) = (x - dx, y - dy, z - dz);
            if !self.bounds.contains_y(oy) || !self.bp_observer_chunks.contains(&(ox >> 4, oz >> 4)) {
                continue;
            }
            if self.get_block(ox, oy, oz) != OBSERVER {
                continue;
            }
            let m = self.get_block_metadata(ox, oy, oz);
            if crate::bp_ext::blocks::observer_facing(m) == f as i32 && m & 8 == 0 {
                // (`ObserverBlock.startSignal`: a tick already waiting is kept, not doubled)
                self.schedule_tick(ox, oy, oz, OBSERVER, OBSERVER_DELAY, 0);
            }
        }
    }

    /// `ObserverBlock.tick`: off -> on (and the tick that turns it off again), on -> off; the block behind is told either way.
    pub(super) fn observer_tick(&mut self, x: i32, y: i32, z: i32) {
        let m = self.get_block_metadata(x, y, z);
        if m & 8 != 0 {
            self.set_block_metadata(x, y, z, m & !8, 2);
        } else {
            self.set_block_metadata(x, y, z, m | 8, 2);
            self.schedule_tick(x, y, z, OBSERVER, OBSERVER_DELAY, 0);
        }
        self.observer_update_back(x, y, z, crate::bp_ext::blocks::observer_facing(m));
    }

    /// `ObserverBlock.updateNeighborsInFront` (the output side, which is behind the observer in this numbering): the block behind and its neighbours except
    /// the observer's cell.
    pub(super) fn observer_update_back(&mut self, x: i32, y: i32, z: i32, facing: i32) {
        let Some(&(dx, dy, dz)) = STEP.get(facing as usize) else { return };
        let (bx, by, bz) = (x - dx, y - dy, z - dz);
        self.neighbor_changed(bx, by, bz, OBSERVER);
        self.update_neighbors_except(bx, by, bz, OBSERVER, facing);
    }

    /// A moving block that is an observer lands (modern `PistonMovingBlockEntity` `finalTick` / `tick`: `Block.updateFromNeighbourShapes(movedState)` asks
    /// the observer's `updateShape` of all six sides, and the one on its facing starts a pulse when it is not powered). So an observer pulses on landing,
    /// whatever the push - a 0-tick pulse that finishes the moving block at once included - and not only when something in front of it changed. A powered
    /// one (`meta` still has bit 8) is switched off by [`World::observer_on_added`] and does not pulse.
    pub(super) fn observer_landed(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        if self.is_multiplayer || self.quiet_neighbors || meta & 8 != 0 || self.get_block(x, y, z) != OBSERVER {
            return;
        }
        self.schedule_tick(x, y, z, OBSERVER, OBSERVER_DELAY, 0);
    }

    /// `ObserverBlock.onPlace`: the chunk joins the index; a block that arrives powered (a piston put it down, a command) has lost its tick, so it is
    /// switched off at once and its back told.
    pub(super) fn observer_on_added(&mut self, x: i32, y: i32, z: i32) {
        self.bp_observer_chunks.insert((x >> 4, z >> 4));
        let m = self.get_block_metadata(x, y, z);
        if m & 8 != 0 {
            self.set_block_metadata(x, y, z, m & !8, 2);
            self.observer_update_back(x, y, z, crate::bp_ext::blocks::observer_facing(m));
        }
    }
}
