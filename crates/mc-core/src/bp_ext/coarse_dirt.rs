//! `bp_coarse_dirt` (BP-15, modern 1.8): coarse dirt is the sub-id 3:1 of dirt. It drops itself, grass and mycelium never spread onto it, a hoe turns it
//! into plain dirt (3:0, not farmland), and 2 dirt and 2 gravel in a square craft 4 of it (`bp_ext::blocks::RECIPES`). A tree, an enderman or a sapling
//! treats it as dirt (they read the id; an enderman keeps the metadata it carries).
//!
//! The item 3 has subtypes (the damage is the coarse bit) only while [`active`]: a process-wide switch, set by the server when it starts with the backport
//! on and by a client from the server's announcement (the stack / merge code reads `item::by_id(..).has_custom_data` without a world). Packed ice
//! (`bp_packed_ice`, block 219) is a plain row in `bp_ext::blocks`.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

/// The dirt block and the metadata / damage of coarse dirt.
pub const DIRT: i32 = 3;
pub const COARSE: i32 = 1;

static ACTIVE: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// A test's own value for its thread (the tests of one process run in parallel and must not see each other's).
    static SCOPED: Cell<Option<bool>> = const { Cell::new(None) };
}

/// Sets the process-wide switch the item table reads.
pub fn set_active(on: bool) {
    ACTIVE.store(on, Ordering::Relaxed);
}

/// Whether the dirt item has its coarse subtype (see the module text).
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

/// Whether the block `id` with metadata `meta` is coarse dirt.
#[inline]
pub const fn is_coarse(id: i32, meta: i32) -> bool {
    id == DIRT && meta == COARSE
}

/// The metadata a placed dirt item of damage `damage` gets: its coarse bit while the switch is on, else 1.6.4's 0 (a plain `BlockItem`).
#[inline]
pub fn placed_meta(on: bool, damage: i32) -> i32 {
    if on { damage & COARSE } else { 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dirt_with_metadata_one_is_coarse() {
        assert!(is_coarse(3, 1));
        assert!(!is_coarse(3, 0) && !is_coarse(2, 1) && !is_coarse(110, 1) && !is_coarse(60, 1));
    }

    #[test]
    fn a_dirt_item_places_its_coarse_bit_only_with_the_switch_on() {
        assert_eq!((placed_meta(true, 1), placed_meta(true, 0), placed_meta(true, 7)), (1, 0, 1));
        assert_eq!(placed_meta(false, 1), 0, "off: 1.6.4's plain dirt");
    }

    #[test]
    fn the_scoped_switch_is_per_thread_and_restores() {
        assert!(!active());
        scoped(true, || {
            assert!(active());
            scoped(false, || assert!(!active()));
            assert!(active());
        });
        assert!(!active());
    }
}
