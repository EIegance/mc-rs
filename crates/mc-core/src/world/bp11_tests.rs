//! The backports of BP-11 on a world: stained glass (201) and its panes (202): placing with the colour, the collision, the panes joining glass and each other,
//! no drop without silk touch, the world stamp. With the set empty nothing of it is reachable (no recipe, no entry) and the glass and panes are 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Aabb, Entity, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

const GLASS: i32 = 201;
const PANE: i32 = 202;

fn on() -> Backports {
    Backports::none().with(Feature::StainedGlass, true)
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

fn collisions(w: &mut World, x: i32, y: i32, z: i32) -> Vec<[f64; 6]> {
    let mut v: Vec<[f64; 6]> = w
        .get_block_collisions(&Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0))
        .into_iter()
        .map(|b| [b.min_x - x as f64, b.min_y - y as f64, b.min_z - z as f64, b.max_x - x as f64, b.max_y - y as f64, b.max_z - z as f64])
        .collect();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v
}

#[test]
fn stained_glass_and_panes_place_with_the_colour_of_the_item_and_stamp_the_world() {
    let (mut w, mut p) = plateau(on());
    assert_eq!(w.bp_blocks_used, 0);
    for (item, x) in [(GLASS, 12), (PANE, 14)] {
        let mut stack = ItemStack::new(item, 3, 5);
        assert!(w.block_item_use_on(&mut p, &mut stack, x, 63, 12, 1, 0.5, 0.5, 0.5), "{item} placed");
        assert_eq!(stack.size, 2);
        assert_eq!((w.get_block(x, 64, 12), w.get_block_metadata(x, 64, 12)), (item, 5), "the colour is the damage of the item");
    }
    assert_eq!(w.bp_blocks_used, 0b110, "bit n = id 200 + n");
    assert_eq!(crate::bp_ext::blocks::stamp_keys(w.bp_blocks_used), ["stained_glass", "stained_glass_pane"]);
    // a damage past 15 keeps the low four bits (as wool does)
    let mut stack = ItemStack::new(GLASS, 1, 0x1F);
    assert!(w.block_item_use_on(&mut p, &mut stack, 10, 63, 12, 1, 0.5, 0.5, 0.5));
    assert_eq!(w.get_block_metadata(10, 64, 12), 15);
}

#[test]
fn stained_glass_is_a_solid_see_through_cube_and_a_pane_is_thin() {
    let (mut w, _) = plateau(on());
    assert!(w.set_block_with_metadata(12, 64, 12, GLASS, 3, 3));
    assert_eq!(collisions(&mut w, 12, 64, 12), [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]], "walls you in");
    let g = crate::block::by_id(GLASS).unwrap();
    assert_eq!((g.opacity, g.solid_render, g.render_layer, g.class), (0, false, 1, "GlassBlock"), "light passes, drawn in the translucent pass");
    let pn = crate::block::by_id(PANE).unwrap();
    assert_eq!((pn.opacity, pn.render_layer, pn.render_type, pn.class), (0, 1, 18, "PaneBlock"));
    assert_eq!((g.mining_time, g.blast_resistance, pn.mining_time, pn.blast_resistance), (0.3, 1.5, 0.3, 1.5), "glass's hardness");
    // vanilla glass keeps its own pass
    assert_eq!(crate::block::by_id(20).unwrap().render_layer, 0);
}

#[test]
fn a_pane_joins_stained_glass_glass_and_the_other_panes() {
    // (PanePost off: a lone pane is the cross of 1.6.4)
    let cross = [[0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625], [0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0]];
    let (mut w, _) = plateau(on());
    for pane in [PANE, 102, 101] {
        w.set_block_with_metadata(12, 64, 12, pane, 0, 3);
        assert_eq!(collisions(&mut w, 12, 64, 12), cross, "{pane} alone");
        // stained glass to the east: the arm towards it only, and the bar along x
        w.set_block_with_metadata(13, 64, 12, GLASS, 4, 3);
        assert_eq!(collisions(&mut w, 12, 64, 12), [[0.5, 0.0, 0.4375, 1.0, 1.0, 0.5625]], "{pane} next to stained glass");
        w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
    }
    // a stained pane joins glass, a glass pane and iron bars, and they join it back
    for other in [20, 102, 101, PANE] {
        w.set_block_with_metadata(12, 64, 12, PANE, 0, 3);
        w.set_block_with_metadata(13, 64, 12, other, 0, 3);
        assert_eq!(collisions(&mut w, 12, 64, 12), [[0.5, 0.0, 0.4375, 1.0, 1.0, 0.5625]], "a stained pane next to {other}");
        if other != 20 {
            assert_eq!(collisions(&mut w, 13, 64, 12).len(), 1, "{other} next to a stained pane: one bar");
        }
        w.set_block_with_metadata(13, 64, 12, 0, 0, 3);
    }
    // 1.6.4's own rule is untouched: a glass pane and iron bars do not join each other
    w.set_block_with_metadata(12, 64, 12, 102, 0, 3);
    w.set_block_with_metadata(13, 64, 12, 101, 0, 3);
    assert_eq!(collisions(&mut w, 12, 64, 12), cross);
}

#[test]
fn a_lone_stained_pane_is_a_post_with_the_pane_post_switch() {
    let (mut w, _) = plateau(on().with(Feature::PanePost, true));
    w.set_block_with_metadata(12, 64, 12, PANE, 9, 3);
    assert_eq!(collisions(&mut w, 12, 64, 12), [[0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625]], "the BP-2 centre post");
    w.set_block_with_metadata(11, 64, 12, GLASS, 9, 3);
    assert_eq!(collisions(&mut w, 12, 64, 12), [[0.0, 0.0, 0.4375, 0.5, 1.0, 0.5625]], "joined to stained glass: the arm, not the post");
}

#[test]
fn stained_glass_drops_nothing_without_silk_touch_and_silk_touch_keeps_the_colour() {
    let (mut w, _) = plateau(on());
    for (id, meta) in [(GLASS, 0), (GLASS, 14), (PANE, 3), (PANE, 15)] {
        w.set_block_with_metadata(2, 64, 2, id, meta, 3);
        w.break_block(2, 64, 2);
        assert_eq!(w.get_block(2, 64, 2), 0);
        assert_eq!(items(&w), [], "{id}:{meta} breaks to nothing");
        // silk touch: the block itself, with its colour (the glass and the panes both)
        assert_eq!(w.silk_touch_drop(id, meta), (id, 1, meta));
    }
}

#[test]
fn with_the_switch_off_the_glass_and_panes_of_1_6_4_are_unchanged_and_a_placed_stained_block_keeps_working() {
    let (mut w, _) = plateau(Backports::none());
    // no recipe and no creative entry
    let ring = [Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(351, 1, 1)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0)), Some(ItemStack::new(20, 1, 0))];
    assert!(crate::bp_ext::blocks::craft(Backports::none(), &crate::crafting::Grid { width: 3, height: 3, items: &ring }).is_none());
    assert!(!crate::bp_ext::blocks::in_creative(Backports::none(), GLASS) && !crate::bp_ext::blocks::in_creative(Backports::none(), PANE));
    // the vanilla pane next to vanilla glass is the same
    w.set_block_with_metadata(12, 64, 12, 102, 0, 3);
    w.set_block_with_metadata(13, 64, 12, 20, 0, 3);
    assert_eq!(collisions(&mut w, 12, 64, 12), [[0.5, 0.0, 0.4375, 1.0, 1.0, 0.5625]]);
    // a block the world has still joins and drops nothing
    w.set_block_with_metadata(13, 64, 12, GLASS, 2, 3);
    assert_eq!(collisions(&mut w, 12, 64, 12), [[0.5, 0.0, 0.4375, 1.0, 1.0, 0.5625]]);
    w.break_block(13, 64, 12);
    assert_eq!(items(&w), []);
}

#[test]
fn torches_stand_on_stained_glass_and_stained_panes_like_on_glass() {
    for (below, name) in [(20, "glass"), (GLASS, "stained glass"), (PANE, "stained pane")] {
        {
            let torch = 50;
            let (mut w, _) = plateau(on());
            // (high over the plateau: no wall can hold the torch)
            w.set_block_with_metadata(12, 70, 12, below, 5, 3);
            assert!(w.torch_can_be_placed(12, 71, 12), "{name}: placing a torch on top");
            // survival: placed with metadata 5 (the floor), it stays through a neighbour update
            w.set_block_with_metadata(12, 71, 12, torch, 5, 3);
            w.torch_neighbor_changed(12, 71, 12);
            assert_eq!(w.get_block(12, 71, 12), torch, "{name}: the torch {torch} survives the neighbour update");
            // and falls when the glass goes
            w.set_block_with_metadata(12, 70, 12, 0, 0, 3);
            w.torch_neighbor_changed(12, 71, 12);
            assert_ne!(w.get_block(12, 71, 12), torch, "{name}: the torch falls with its support");
        }
    }
    // the side of stained glass holds nothing (it is no solid cube), and a torch over air has nothing
    let (mut w, _) = plateau(on());
    w.set_block_with_metadata(20, 70, 20, GLASS, 0, 3);
    assert!(!w.torch_can_be_placed(21, 70, 20));
    assert!(!w.torch_can_be_placed(12, 71, 12));
}
