//! `bp_mushroom_silk`: silk touch on a giant mushroom block gives a block that places with the right look.
//!
//! 1.6.4 (`MushroomBlock`'s item has no subtypes, `world/mining.rs` `silk_touch_drop`): silk touch gives damage 0 and the placed block is metadata 0,
//! pores on every side. Modern gives the cap block (skin on every side) or the stem block. Here the item 99 / 100 has subtypes while the
//! backport is on: damage 14 is the cap (metadata 14, skin on all six sides), 15 the stem (metadata 15). A block mined with metadata 10 or 15 (a stem)
//! gives 15, any other 14. (Modern per-face pores need six booleans 1.6.4's metadata cannot hold: no neighbour pores, a known difference.)

use mc_backports::{Backports, Feature};
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the item 99 / 100 has subtypes in this process (see [`crate::item::by_id`]): set by the server when it starts with the backport on
/// and by a client from the server's announcement.
static SUBTYPES: AtomicBool = AtomicBool::new(false);

/// Sets the process-wide flag the item table reads.
pub fn set_subtypes(on: bool) {
    SUBTYPES.store(on, Ordering::Relaxed);
}

/// Whether the huge mushroom items have subtypes now.
pub fn subtypes() -> bool {
    SUBTYPES.load(Ordering::Relaxed)
}

/// The damage of the item a silk touch pickaxe gets from a huge mushroom block of this metadata.
pub fn silk_damage(meta: i32) -> i32 {
    if matches!(meta, 10 | 15) {
        15
    } else {
        14
    }
}

/// The metadata a block item of this damage places (`getBlockMetadata`): 14 and 15 with the backport on, else 0 as in 1.6.4.
pub fn placed_meta(b: Backports, damage: i32) -> i32 {
    if b.is(Feature::MushroomSilk) && matches!(damage, 14 | 15) {
        damage
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silk_touch_gives_a_cap_or_a_stem_and_the_item_places_it_back() {
        // a cap block (any cap metadata, the all-skin 14, the pores 0) gives the cap; the stem sides (10) and the all-stem 15 give the stem
        for meta in [0, 1, 5, 9, 14] {
            assert_eq!(silk_damage(meta), 14, "meta {meta}");
        }
        for meta in [10, 15] {
            assert_eq!(silk_damage(meta), 15, "meta {meta}");
        }
        let on = Backports::all();
        assert_eq!(placed_meta(on, 14), 14);
        assert_eq!(placed_meta(on, 15), 15);
        assert_eq!(placed_meta(on, 0), 0);
        assert_eq!(placed_meta(on, 7), 0, "only the two silk touch subtypes place their own look");
        assert_eq!(placed_meta(Backports::none(), 14), 0, "off: 1.6.4's plain block item");
    }
}
