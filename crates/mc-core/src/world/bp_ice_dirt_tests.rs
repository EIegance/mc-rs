//! The backports of BP-15 on a world: packed ice (219) and coarse dirt (dirt 3:1). Packed ice: the row, the Silk Touch drop, the pickaxe rules, the map colour. Coarse dirt:
//! placing, the drop, grass and mycelium never spreading onto it, the hoe, the recipe, the item subtype. With the switches off nothing of it is reachable and dirt is 1.6.4's.

use super::*;
use crate::bp_ext::{blocks, coarse_dirt};
use crate::chunk::Chunk;
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const ICE: i32 = 219;

fn on() -> Backports {
    Backports::none().with(Feature::PackedIce, true).with(Feature::CoarseDirt, true)
}

/// A stone plateau (y 0..=63) over 3 x 3 chunks with the backports `b`, and a survival player standing at (8.5, 64, 8.5).
fn plateau(b: Backports) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = 1;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn items(w: &World) -> Vec<(i32, i32)> {
    let mut v: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.stack.metadata)) } else { None }).collect();
    v.sort();
    v
}

fn grid<'a>(items: &'a [Option<ItemStack>], size: usize) -> crate::crafting::Grid<'a> {
    crate::crafting::Grid { width: size, height: size, items }
}

// ---------------------------------------------------------------------------------------------------------------- packed ice

#[test]
fn packed_ice_is_an_opaque_slippery_cube_that_needs_no_tool_and_has_ices_sounds() {
    let b = crate::block::by_id(ICE).expect("a row for packed ice");
    let ice = crate::block::by_id(79).unwrap();
    assert_eq!((b.slipperiness, ice.slipperiness), (0.98f32, 0.98f32), "ice's slipperiness");
    assert_eq!((b.mining_time, b.blast_resistance), (0.5, ice.blast_resistance), "hardness 0.5 like ice");
    assert!(b.solid_render && b.is_cube && b.is_solid && b.opacity == 255, "a full opaque cube (ice is translucent)");
    assert!(!ice.solid_render && ice.opacity < 255);
    assert!(!b.ticks_randomly, "it never melts (ice ticks randomly)");
    assert!(!b.has_block_entity && b.light == 0);
    assert_eq!((b.sounds.break_sound, b.sounds.step_sound), (ice.sounds.break_sound, ice.sounds.step_sound), "glass and ice sounds");
    assert!(b.material.props().solid_blocking && b.material.props().tool_not_required, "a normal cube, dug by hand too");
    // the static tables the lighting and the mesher read agree
    assert_eq!((crate::block::opacity(ICE), crate::block::light(ICE)), (255, 0));
    assert!(World::can_place_id(ICE) && blocks::is_block(ICE));
    assert_eq!(blocks::display_name(ICE), Some("Packed Ice"));
    assert_eq!(crate::item_display_names::display_name(ICE, 0), "Packed Ice");
    assert_eq!(crate::item::by_id(ICE).map(|i| (i.max_stack_size, i.has_custom_data)), Some((64, false)));
}

#[test]
fn packed_ice_has_no_recipe_and_is_a_creative_entry_only_with_its_switch() {
    assert!(!blocks::crafts(on(), ICE), "1.8 had no recipe for it");
    assert!(blocks::in_creative(on(), ICE) && !blocks::in_creative(Backports::none(), ICE));
    assert_eq!(blocks::feature_of(ICE), Some(Feature::PackedIce));
    assert_eq!(blocks::stamp_key(ICE), Some("packed_ice"));
    // the only switch that matters is its own
    assert!(!blocks::in_creative(Backports::none().with(Feature::CoarseDirt, true), ICE));
}

#[test]
fn packed_ice_drops_nothing_without_silk_touch_and_itself_with_it_and_leaves_no_water() {
    let (mut w, mut p) = plateau(on());
    let sel = p.held_idx();
    // by hand: nothing, and no water over the stone floor (ice would make flowing water there)
    w.set_block_with_metadata(12, 64, 12, ICE, 0, 3);
    p.inventory.items[sel] = None;
    w.break_block(12, 64, 12);
    assert_eq!((w.get_block(12, 64, 12), items(&w)), (0, vec![]));
    w.set_block_with_metadata(12, 64, 12, ICE, 0, 3);
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    w.player_after_mined(&mut p, 12, 64, 12, ICE, 0);
    assert_eq!(items(&w), [], "no drop by hand");
    assert_eq!(w.get_block(12, 64, 12), 0, "and no water where it stood");
    // a pickaxe without Silk Touch: still nothing
    p.inventory.items[sel] = Some(ItemStack::new(257, 1, 0));
    w.player_after_mined(&mut p, 12, 64, 12, ICE, 0);
    assert_eq!((items(&w), w.get_block(12, 64, 12)), (vec![], 0));
    // Silk Touch: the block itself
    let mut pick = ItemStack::new(257, 1, 0);
    crate::enchant::add_enchantment(&mut pick, 33, 1);
    p.inventory.items[sel] = Some(pick);
    w.player_after_mined(&mut p, 12, 64, 12, ICE, 0);
    assert_eq!(items(&w), [(ICE, 0)]);
    assert_eq!(w.silk_touch_drop(ICE, 0), (ICE, 1, 0));
}

#[test]
fn packed_ice_is_dug_as_ice_by_any_pickaxe() {
    // 1.6.4's table for ice (79): every pickaxe has its tier speed, no tool is "required"
    for pick in [257, 270, 274, 278, 285] {
        assert_eq!(crate::bp_ext::tools::tool_rules_block(ICE), 79);
        assert_eq!(crate::tool_table::tool_for(pick, crate::bp_ext::tools::tool_rules_block(ICE)), crate::tool_table::tool_for(pick, 79));
    }
    let (w, _) = plateau(on());
    assert!(w.tool_for(257, ICE).0 > w.tool_for(0, ICE).0, "an iron pickaxe digs it faster than a hand");
}

#[test]
fn packed_ice_does_not_melt_in_light() {
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(12, 64, 12, ICE, 0, 3);
    for _ in 0..200 {
        w.random_tick_block(ICE, 12, 64, 12);
    }
    assert_eq!(w.get_block(12, 64, 12), ICE);
}

#[test]
fn packed_ice_stands_in_as_ice_for_a_client_that_lacks_it() {
    assert_eq!(crate::fallback::stand_in_block(ICE), Some(79));
    assert_eq!(crate::fallback::stand_in_item(ICE), Some(79));
}

// ---------------------------------------------------------------------------------------------------------------- coarse dirt

#[test]
fn a_coarse_dirt_item_places_coarse_dirt_and_a_plain_dirt_item_dirt() {
    let (mut w, mut p) = plateau(on());
    let mut coarse = ItemStack::new(3, 4, 1);
    assert!(w.block_item_use_on(&mut p, &mut coarse, 12, 63, 12, 1, 0.5, 0.5, 0.5));
    assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (3, 1));
    let mut dirt = ItemStack::new(3, 4, 0);
    assert!(w.block_item_use_on(&mut p, &mut dirt, 14, 63, 12, 1, 0.5, 0.5, 0.5));
    assert_eq!((w.get_block(14, 64, 12), w.get_block_metadata(14, 64, 12)), (3, 0));
}

#[test]
fn with_the_switch_off_a_dirt_item_of_damage_one_places_plain_dirt_and_nothing_else_changes() {
    let (mut w, mut p) = plateau(Backports::none());
    let mut coarse = ItemStack::new(3, 4, 1);
    assert!(w.block_item_use_on(&mut p, &mut coarse, 12, 63, 12, 1, 0.5, 0.5, 0.5));
    assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (3, 0), "1.6.4's plain BlockItem");
    // a dirt block with metadata 1 (a world that had it) drops plain dirt
    w.set_block_with_metadata(14, 64, 12, 3, 1, 3);
    w.break_block(14, 64, 12);
    assert_eq!(items(&w), [(3, 0)]);
    coarse_dirt::scoped(false, || assert_eq!(crate::item::by_id(3).map(|i| i.has_custom_data), Some(false), "the item table is 1.6.4's: dirt has no subtypes"));
}

#[test]
fn coarse_dirt_drops_itself_and_plain_dirt_and_grass_and_farmland_drop_dirt() {
    let (mut w, _) = plateau(on());
    for (id, meta, want) in [(3, 1, (3, 1)), (3, 0, (3, 0)), (2, 0, (3, 0)), (60, 0, (3, 0)), (110, 0, (3, 0))] {
        w.set_block_with_metadata(12, 64, 12, id, meta, 3);
        w.break_block(12, 64, 12);
        assert_eq!(items(&w), [want], "{id}:{meta}");
        w.entity_map.clear();
    }
}

#[test]
fn silk_touch_keeps_coarse_dirt_with_its_damage_while_the_item_has_subtypes() {
    coarse_dirt::scoped(true, || {
        let (w, _) = plateau(on());
        assert_eq!(w.silk_touch_drop(3, 1), (3, 1, 1));
        assert_eq!(w.silk_touch_drop(3, 0), (3, 1, 0));
        assert_eq!(crate::item::by_id(3).map(|i| i.has_custom_data), Some(true), "coarse dirt stacks apart from dirt");
        assert_eq!(crate::item_display_names::display_name(3, 1), "Coarse Dirt");
        assert_eq!(crate::item_display_names::display_name(3, 0), "Dirt");
    });
    coarse_dirt::scoped(false, || assert_eq!(crate::item_display_names::display_name(3, 1), "Dirt"));
}

/// How many random ticks of the grass block at (8, 63, 8) it takes until `target` (a dirt cell beside it, at its own height) is grass, or 1500 ticks.
fn ticks_until_grass(w: &mut World, id: i32, target: (i32, i32, i32)) -> Option<i32> {
    for t in 1..=1500 {
        w.random_tick_block(id, 8, 63, 8);
        if w.get_block(target.0, target.1, target.2) == id {
            return Some(t);
        }
    }
    None
}

#[test]
fn grass_and_mycelium_spread_to_dirt_but_never_to_coarse_dirt() {
    for source in [2, 110] {
        let (mut w, _) = plateau(on());
        w.set_block_with_metadata(8, 63, 8, source, 0, 3);
        w.set_block_with_metadata(7, 63, 8, 3, 1, 3); // coarse, west
        w.set_block_with_metadata(9, 63, 8, 3, 0, 3); // dirt, east
        assert!(w.get_raw_brightness(8, 64, 8) >= 9, "daylight over the plateau");
        assert!(ticks_until_grass(&mut w, source, (9, 63, 8)).is_some(), "{source} spreads onto plain dirt");
        // ... though the same ticks had every chance to take the coarse dirt as well
        for _ in 0..1500 {
            w.random_tick_block(source, 8, 63, 8);
        }
        assert_eq!((w.get_block(7, 63, 8), w.get_block_metadata(7, 63, 8)), (3, 1), "{source}: coarse dirt stays coarse dirt");
    }
}

#[test]
fn with_the_switch_off_grass_spreads_onto_dirt_whatever_its_metadata_as_in_1_6_4() {
    let (mut w, _) = plateau(Backports::none());
    w.set_block_with_metadata(8, 63, 8, 2, 0, 3);
    w.set_block_with_metadata(7, 63, 8, 3, 1, 3);
    assert!(ticks_until_grass(&mut w, 2, (7, 63, 8)).is_some(), "off: dirt is dirt");
}

#[test]
fn a_hoe_turns_coarse_dirt_into_dirt_not_farmland_and_dirt_and_grass_into_farmland() {
    let (mut w, mut p) = plateau(on());
    for (id, meta, want) in [(3, 1, (3, 0)), (3, 0, (60, 0)), (2, 0, (60, 0))] {
        w.set_block_with_metadata(12, 63, 12, id, meta, 3);
        let mut hoe = ItemStack::new(290, 1, 0);
        assert!(w.hoe_use_on(&mut p, &mut hoe, 12, 63, 12, 1), "{id}:{meta}");
        assert_eq!((w.get_block(12, 63, 12), w.get_block_metadata(12, 63, 12)), want, "{id}:{meta}");
        assert_eq!(hoe.metadata, 1, "the hoe wears by one");
    }
    // not from below, and not under a block
    w.set_block_with_metadata(12, 63, 12, 3, 1, 3);
    assert!(!w.hoe_use_on(&mut p, &mut ItemStack::new(290, 1, 0), 12, 63, 12, 0));
    w.set_block_with_metadata(12, 64, 12, 1, 0, 3);
    assert!(!w.hoe_use_on(&mut p, &mut ItemStack::new(290, 1, 0), 12, 63, 12, 1));
    assert_eq!((w.get_block(12, 63, 12), w.get_block_metadata(12, 63, 12)), (3, 1));
}

#[test]
fn with_the_switch_off_a_hoe_tills_dirt_whatever_its_metadata() {
    let (mut w, mut p) = plateau(Backports::none());
    w.set_block_with_metadata(12, 63, 12, 3, 1, 3);
    assert!(w.hoe_use_on(&mut p, &mut ItemStack::new(290, 1, 0), 12, 63, 12, 1));
    assert_eq!(w.get_block(12, 63, 12), 60);
}

#[test]
fn two_dirt_and_two_gravel_in_a_square_craft_four_coarse_dirt_either_way_round() {
    let (d, g) = (|| Some(ItemStack::new(3, 1, 0)), || Some(ItemStack::new(13, 1, 0)));
    let c = |items: &[Option<ItemStack>], size| blocks::craft(on(), &grid(items, size)).map(|s| (s.id, s.size, s.metadata));
    assert_eq!(c(&[d(), g(), g(), d()], 2), Some((3, 4, 1)));
    assert_eq!(c(&[g(), d(), d(), g()], 2), Some((3, 4, 1)), "the other diagonal (mirrored)");
    // in a crafting table's 3 x 3, anywhere in it
    let table = [d(), g(), None, g(), d(), None, None, None, None];
    assert_eq!(c(&table, 3), Some((3, 4, 1)));
    // 3 dirt and 1 gravel, a row, or a coarse dirt as an ingredient: no
    assert_eq!(c(&[d(), g(), d(), d()], 2), None);
    assert_eq!(c(&[d(), d(), g(), g()], 2), None, "a row is no square diagonal");
    assert_eq!(c(&[Some(ItemStack::new(3, 1, 1)), g(), g(), d()], 2), None, "coarse dirt is no dirt");
    // the switch is the recipe's
    assert!(blocks::craft(Backports::none(), &grid(&[d(), g(), g(), d()], 2)).is_none());
    assert!(blocks::craft(Backports::none().with(Feature::PackedIce, true), &grid(&[d(), g(), g(), d()], 2)).is_none());
    assert!(blocks::crafts(on(), 3));
}
