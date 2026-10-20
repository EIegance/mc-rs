//! NP4 reachability audit, as tests: the panics "using item {id} is not ported" (`interact.rs`) and "placing item {block} is not
//! ported" (`mining.rs`) are reached by no item the original has. The sets are checked against the generated item registry
//! (`Item.BY_ID`), so a registry change that opens a path fails here.

use mc_core::item_table::ITEMS;
use mc_core::world::mining::{is_placeable_item, use_not_ported};

/// The ids `handle_player_use_inner` answers before it asks `use_not_ported` (buckets, boat, potions, bottles, spawn egg, bottle
/// o' enchanting, empty map, carrot on a stick): their `startUsing` is ported in the chain above the guard.
const HANDLED_BEFORE_THE_GUARD: [i32; 10] = [325, 326, 327, 333, 373, 374, 383, 384, 395, 398];

#[test]
fn every_item_that_has_a_start_using_is_ported() {
    for p in ITEMS.iter().filter(|p| p.id >= 256) {
        if use_not_ported(p.id) {
            assert!(HANDLED_BEFORE_THE_GUARD.contains(&p.id), "item {} reaches `using item is not ported`", p.id);
        }
    }
}

#[test]
fn every_block_item_is_placeable() {
    for p in ITEMS.iter().filter(|p| p.id < 256) {
        assert!(is_placeable_item(p.id), "block item {} reaches `placing item is not ported`", p.id);
    }
    for b in mc_core::block::all().iter().filter(|b| b.id < 256) {
        assert!(is_placeable_item(b.id), "block {} reaches `placing item is not ported`", b.id);
    }
}
