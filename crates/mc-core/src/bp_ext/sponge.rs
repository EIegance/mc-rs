//! `bp_sponge` (BP-6): the modern sponge. A sponge that is placed, or whose neighbour changes (water flows into it), soaks up the water around it and
//! becomes a wet sponge; a furnace or the Nether dries a wet sponge.
//!
//! Modern (1.21.7 `SpongeBlock.removeWaterBreadthFirstSearch`, `BlockPos.breadthFirstTraversal(origin, 6, 65, ..)`): a breadth-first search from the sponge
//! through the six neighbours (down, up, north, south, west, east), at most 6 steps away and at most 65 cells visited with the sponge itself counted, so at
//! most 64 water cells go. It becomes wet when at least one went. 1.6.4 has water (flowing 8, still 9) and nothing else a sponge takes (no kelp, no
//! waterlogging). The wet sponge is the sub-id 19:1 of the sponge block; a placed wet sponge in the Nether dries at once (`WetSpongeBlock.onPlace`) and a
//! furnace smelts it back to a sponge (200 ticks, 0.15 experience); an empty bucket in the fuel slot becomes a water bucket
//! (`AbstractFurnaceBlockEntity.burn`).
//!
//! The item 19 has subtypes (the damage is the wet bit) only while [`active`]: a process-wide switch, set by the server when it starts with the backport on
//! and by a client from the server's announcement (the stack / merge code reads `item::by_id(..).has_custom_data` without a world).

use std::cell::Cell;
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};

/// The search stops this many steps from the sponge (modern `MAX_DEPTH`).
pub const MAX_DEPTH: i32 = 6;
/// The search stops once this many cells were taken in, the sponge included (the 65 of `breadthFirstTraversal(.., 65, ..)`): 64 water cells at most.
pub const MAX_COUNT: usize = 65;
/// The sponge block and the damage / metadata bit of the wet one.
pub const SPONGE: i32 = 19;
pub const WET: i32 = 1;
/// 1.6.4's bucket (empty) and water bucket.
pub const BUCKET: i32 = 325;
pub const WATER_BUCKET: i32 = 326;
/// The experience of smelting a wet sponge (modern recipe `experience`).
pub const SMELT_XP: f32 = 0.15;

/// The neighbours in `Direction.values()` order: down, up, north (-z), south (+z), west (-x), east (+x).
const DIRS: [(i32, i32, i32); 6] = [(0, -1, 0), (0, 1, 0), (0, 0, -1), (0, 0, 1), (-1, 0, 0), (1, 0, 0)];

static ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch the item table and the furnace recipe read.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether the sponge has its modern subtypes and the furnace dries it (see the module text).
pub fn active() -> bool {
    SCOPED.with(Cell::get).unwrap_or_else(|| ACTIVE.load(Ordering::Relaxed))
}

/// Runs `f` with the switch at `on` for this thread only (tests).
pub fn scoped<R>(on: bool, f: impl FnOnce() -> R) -> R {
    let old = SCOPED.with(|s| s.replace(Some(on)));
    let r = f();
    SCOPED.with(|s| s.set(old));
    r
}

/// The water cells a sponge at `origin` takes, in the order the search visits them (the sponge itself is not listed). `is_water(x, y, z)` says whether a
/// cell holds water; a cell that does not is not entered, so the search runs through water only.
pub fn absorbed(origin: (i32, i32, i32), mut is_water: impl FnMut(i32, i32, i32) -> bool) -> Vec<(i32, i32, i32)> {
    let mut queue: VecDeque<((i32, i32, i32), i32)> = VecDeque::new();
    let mut seen: HashSet<(i32, i32, i32)> = HashSet::new();
    let mut out = Vec::new();
    let mut count = 0usize;
    queue.push_back((origin, 0));
    while let Some((pos, depth)) = queue.pop_front() {
        if !seen.insert(pos) {
            continue;
        }
        if pos != origin {
            if !is_water(pos.0, pos.1, pos.2) {
                continue;
            }
            out.push(pos);
        }
        count += 1;
        if count >= MAX_COUNT {
            break;
        }
        if depth < MAX_DEPTH {
            for (dx, dy, dz) in DIRS {
                queue.push_back(((pos.0 + dx, pos.1 + dy, pos.2 + dz), depth + 1));
            }
        }
    }
    out
}

/// The pitch of the wet sponge's drying hiss (modern `(1.0F + random * 0.2F) * 0.7F`) for the random float `r`.
pub fn dry_pitch(r: f32) -> f32 {
    (1.0f32 + r * 0.2f32) * 0.7f32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sea(x: i32, y: i32, z: i32) -> bool {
        // everything below y = 64 is water but the cell of the sponge's own block (the search never asks for the origin)
        y < 64 && (-30..30).contains(&x) && (-30..30).contains(&z)
    }

    #[test]
    fn a_big_sea_gives_exactly_64_cells_all_within_6_steps() {
        let got = absorbed((0, 63, 0), sea);
        assert_eq!(got.len(), 64, "the sponge itself is the 65th cell");
        assert!(got.iter().all(|p| p.0.abs() + (p.1 - 63).abs() + p.2.abs() <= MAX_DEPTH), "taxicab distance");
        let unique: HashSet<_> = got.iter().collect();
        assert_eq!(unique.len(), 64);
        // nearest first: the first six cells are the sponge's neighbours that are water (down, north, south, west, east; up is air)
        let first: Vec<_> = got[..5].to_vec();
        assert_eq!(first, [(0, 62, 0), (0, 63, -1), (0, 63, 1), (-1, 63, 0), (1, 63, 0)]);
    }

    #[test]
    fn a_small_pool_is_taken_whole_and_a_cell_past_6_steps_stays() {
        // a straight channel of water along x from 1 to 8: the search reaches 6 steps only
        let channel = |x: i32, y: i32, z: i32| y == 64 && z == 0 && (1..=8).contains(&x);
        let got = absorbed((0, 64, 0), channel);
        assert_eq!(got, (1..=6).map(|x| (x, 64, 0)).collect::<Vec<_>>());
        // no water at all: nothing, so the sponge stays dry
        assert!(absorbed((0, 64, 0), |_, _, _| false).is_empty());
    }

    #[test]
    fn water_behind_a_wall_is_not_reached() {
        // a pool whose cells touch the sponge only through a solid cell
        let pool = |x: i32, y: i32, z: i32| y == 64 && z == 0 && (2..=4).contains(&x);
        assert!(absorbed((0, 64, 0), pool).is_empty(), "x = 1 is not water, so the search ends");
    }

    #[test]
    fn the_switch_is_per_thread_when_scoped_and_the_hiss_is_lower_than_a_fizz() {
        assert!(!active());
        scoped(true, || {
            assert!(active());
            scoped(false, || assert!(!active()));
            assert!(active());
            std::thread::spawn(|| assert!(!active())).join().unwrap();
        });
        assert!(!active());
        assert!((dry_pitch(0.0) - 0.7).abs() < 1e-6 && (dry_pitch(1.0) - 0.84).abs() < 1e-6);
    }
}
