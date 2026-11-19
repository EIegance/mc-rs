//! VOX-SCAFFOLD: the masons' dirt scaffold (pure). Design: `docs/extensions/villagers/THREATS.md`, "The masons' scaffold".
//!
//! A mason that cannot reach a repair cell from the ground pillars up beside the wall the way a player does (hop, place dirt under itself),
//! works from the top and takes its dirt away top-down. Every block it places is written down here BEFORE it is placed (a village's list,
//! saved with the village), so none is ever forgotten: a mason that dies, changes its job, a save and reload, a siege that restarts: the list
//! stays and any mason removes what is on it. No materials: dirt is neither taken from nor added to any inventory.

/// The tallest pillar (blocks) a mason builds, and the village's list cap (several pillars and the escapes' blocks).
pub const MAX_H: i32 = 8;
pub const MAX_CELLS: usize = 64;
/// Ticks between a mason's hops while it builds (a player pillars at about this pace), and between two blocks of its descent.
pub const HOP_TICKS: i64 = 14;
pub const DOWN_TICKS: i64 = 10;
/// The descent when a monster is near: one block per this many ticks.
pub const DOWN_FAST_TICKS: i64 = 3;
/// Work time (ticks) at a scaffold block the mason takes away from where it stands (the arm swings).
pub const BREAK_TICKS: i64 = 24;
/// No scaffold is built, and the one standing comes down fast, while a hostile monster is within this many blocks.
pub const SAFE_RANGE: f64 = 20.0;
/// A mason that cannot get out of a pit for this many ticks builds itself out.
pub const STUCK_TICKS: i64 = 60;
/// A job nobody has touched for this long is dead (its mason died or left): its blocks wait on the list for any mason.
pub const JOB_DEAD_TICKS: i64 = 600;

/// A recorded block no mason could be planned a pillar to reach: a failed attempt counts at most once per this many ticks, and after
/// `FAIL_MAX` the masons leave the cell alone (`vox_scaffold_pick`) and it crumbles top-down (see `CRUMBLE_GAP`).
pub const FAIL_MAX: u8 = 2;
pub const FAIL_GAP: i64 = 400;
/// A loaded village whose list is not empty and that has no adult mason for this long (3 minutes): its scaffold crumbles away, top-down.
pub const NO_MASON_TICKS: i64 = 3_600;
/// Ticks between two crumbled blocks of one village (the dirt slumps away from the top, one block at a time).
pub const CRUMBLE_GAP: i64 = 40;

const DIRT: i32 = 3;

/// The dirt a scaffold is made of.
pub fn is_scaffold_block(id: i32) -> bool {
    id == DIRT
}

/// A block of ground a pillar may stand on: plain earth and stone. Never a field (farmland), a road (gravel, cobble, planks, stone brick), a
/// bed, a workstation or a door.
pub fn ground_ok(id: i32) -> bool {
    matches!(id, 1 | 2 | 3 | 12 | 24 | 82 | 110)
}

/// A column cell a pillar may be built in: air or a plain plant (grass, a flower), never a crop, a door, a gate, a ladder or a liquid.
pub fn cell_free(id: i32) -> bool {
    matches!(id, 0 | 31 | 37 | 38)
}

/// The cells of a village's scaffold, in the order they were placed.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Scaffold {
    pub cells: Vec<[i32; 3]>,
}

impl Scaffold {
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty()
    }

    pub fn has(&self, p: [i32; 3]) -> bool {
        self.cells.contains(&p)
    }

    /// Records a block that is ABOUT to be placed. `false` (the caller places nothing): the list is full.
    pub fn add(&mut self, p: [i32; 3]) -> bool {
        if self.has(p) {
            return true;
        }
        if self.cells.len() >= MAX_CELLS {
            return false;
        }
        self.cells.push(p);
        true
    }

    pub fn remove(&mut self, p: [i32; 3]) -> bool {
        let n = self.cells.len();
        self.cells.retain(|c| *c != p);
        n != self.cells.len()
    }

    /// The cell a mason takes away next: the highest one (top-down), the earliest placed among equals, that `skip` does not refuse.
    pub fn top(&self, skip: &dyn Fn([i32; 3]) -> bool) -> Option<[i32; 3]> {
        let mut best: Option<[i32; 3]> = None;
        for c in self.cells.iter().filter(|c| !skip(**c)) {
            if best.is_none_or(|b| c[1] > b[1]) {
                best = Some(*c);
            }
        }
        best
    }

    pub fn encode_into(&self, o: &mut Vec<i32>) {
        for c in &self.cells {
            o.extend_from_slice(c);
        }
    }

    /// The head slot 16 holds the count tagged with [`SAVE_TAG`]: that slot saved a number of another meaning until 2026-11-17 (the off-screen results'
    /// `pending_blocks`), so an older save can hold any value there. No version bump (a version change would wipe the whole threat state).
    pub const SAVE_TAG: i32 = 0x5CAF_0000;

    /// The value saved in slot 16 for `n` cells: 0 for none, else the tagged count.
    pub fn tag(n: usize) -> i32 {
        if n == 0 {
            0
        } else {
            Self::SAVE_TAG | (n.min(MAX_CELLS) as i32)
        }
    }

    /// The count a slot-16 value stands for: its low 16 bits when it carries the tag, else 0 (an old save's other meaning).
    pub fn untag(a16: i32) -> i32 {
        if a16 & !0xFFFF == Self::SAVE_TAG {
            a16 & 0xFFFF
        } else {
            0
        }
    }

    /// Reads `n` cells (a short tail gives what could be read).
    pub fn decode(n: i32, a: &[i32]) -> Scaffold {
        let n = n.clamp(0, MAX_CELLS as i32) as usize;
        Scaffold { cells: a.as_chunks::<3>().0.iter().take(n).map(|c| [c[0], c[1], c[2]]).collect() }
    }

    /// How many ints [`Scaffold::encode_into`] writes for the count `n` read from the head.
    pub fn saved_ints(n: i32) -> usize {
        3 * n.clamp(0, MAX_CELLS as i32) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_is_capped_deduplicated_and_top_down() {
        let mut s = Scaffold::default();
        assert!(s.top(&|_| false).is_none());
        for y in 64..70 {
            assert!(s.add([1, y, 1]));
        }
        assert!(s.add([1, 66, 1]), "a cell twice is one");
        assert_eq!(s.cells.len(), 6);
        assert_eq!(s.top(&|_| false), Some([1, 69, 1]));
        assert_eq!(s.top(&|c| c[1] == 69), Some([1, 68, 1]));
        assert!(s.remove([1, 69, 1]) && !s.remove([1, 69, 1]));
        for i in 0..MAX_CELLS as i32 {
            s.add([9, 64, i]);
        }
        assert!(!s.add([5, 5, 5]), "the cap refuses: nothing is placed");
        assert_eq!(s.cells.len(), MAX_CELLS);
    }

    #[test]
    fn the_list_survives_a_save() {
        let s = Scaffold { cells: vec![[1, 64, -3], [1, 65, -3], [-7, 70, 100_000]] };
        let mut o = vec![];
        s.encode_into(&mut o);
        assert_eq!(o.len(), Scaffold::saved_ints(3));
        assert_eq!(Scaffold::decode(3, &o), s);
        assert_eq!(Scaffold::decode(3, &o[..4]).cells.len(), 1, "a short tail");
        assert!(Scaffold::decode(-1, &o).is_empty());
    }

    #[test]
    fn slot_16_of_an_old_save_is_no_scaffold_count() {
        // (until 2026-11-17 the slot saved `pending_blocks`: any value)
        for old in [1, 7, 64, 5000, 123_456, i32::MAX, -1, -123_456] {
            assert_eq!(Scaffold::untag(old), 0, "{old}");
        }
        assert_eq!((Scaffold::tag(0), Scaffold::untag(0)), (0, 0));
        for n in [1usize, 5, MAX_CELLS] {
            assert_eq!(Scaffold::untag(Scaffold::tag(n)), n as i32);
        }
    }
}
