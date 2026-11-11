//! The backports of BP-2 (Building) on a world: floor and ceiling buttons, buttons and levers on posts, the pane post's collision, a second minecart
//! on a rail, a spawn egg on a spawner, the re-dye recipe. With the set empty (a world's default) every one of them is 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{Aabb, Entity, PlayerEntity};
use crate::item::ItemStack;
use mc_backports::{Backports, Feature};

/// A stone plateau (y 0..=63) over 3 x 3 chunks, the backports `b`, and a survival player standing at (8.5, 64, 8.5).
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

/// Uses a stack of `item` on the face of the block at (x, y, z); returns whether the click was taken and the stack's size after it.
fn click(w: &mut World, p: &mut PlayerEntity, item: i32, (x, y, z): (i32, i32, i32), face: i32) -> (bool, i32) {
    let mut stack = ItemStack::new(item, 1, 0);
    let took = w.block_item_use_on(p, &mut stack, x, y, z, face, 0.5, 0.5, 0.5);
    (took, stack.size)
}

const FLOOR: Feature = Feature::FloorButtons;
const POSTS: Feature = Feature::PostMounts;

fn only(fs: &[Feature]) -> Backports {
    fs.iter().fold(Backports::none(), |b, f| b.with(*f, true))
}

#[test]
fn a_button_goes_on_top_of_a_block_and_under_one() {
    for button in [77, 143] {
        let (mut w, mut p) = plateau(only(&[FLOOR]));
        // the floor: a button on the top of the plateau; yaw 0 turns it one way, a quarter turn the other
        assert_eq!(click(&mut w, &mut p, button, (12, 63, 12), 1).1, 0, "used up");
        assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (button, 5), "floor, along x");
        p.base.yaw = 90.0;
        click(&mut w, &mut p, button, (14, 63, 12), 1);
        assert_eq!((w.get_block(14, 64, 12), w.get_block_metadata(14, 64, 12)), (button, 6), "floor, along z");
        // the ceiling: under a block hanging in the air
        w.set_block_with_metadata(12, 66, 12, 1, 0, 3);
        p.base.yaw = 0.0;
        click(&mut w, &mut p, button, (12, 66, 12), 0);
        assert_eq!((w.get_block(12, 65, 12), w.get_block_metadata(12, 65, 12)), (button, 7), "ceiling, along x");
        p.base.yaw = 90.0;
        w.set_block_with_metadata(14, 66, 12, 1, 0, 3);
        click(&mut w, &mut p, button, (14, 66, 12), 0);
        assert_eq!((w.get_block(14, 65, 12), w.get_block_metadata(14, 65, 12)), (button, 0), "ceiling, along z");
    }
}

#[test]
fn a_wall_button_is_unchanged_with_the_switch_on_and_floors_are_refused_with_it_off() {
    for (b, label) in [(only(&[FLOOR]), "on"), (Backports::none(), "off"), (only(&[Feature::PanePost]), "another switch")] {
        let (mut w, mut p) = plateau(b);
        w.set_block_with_metadata(12, 64, 12, 1, 0, 3);
        // the +z side of a block (face 3): the button sits at z + 1 on its wall, metadata 3 as in 1.6.4
        let (took, left) = click(&mut w, &mut p, 77, (12, 64, 12), 3);
        assert!(took, "{label}");
        assert_eq!(left, 0, "{label}: placed");
        assert_eq!(w.get_block(12, 64, 13), 77, "{label}");
        assert_eq!(w.get_block_metadata(12, 64, 13), 3, "{label}: as in 1.6.4");
    }
    for b in [Backports::none(), only(&[Feature::PanePost]), only(&[POSTS])] {
        let (mut w, mut p) = plateau(b);
        let (_, left) = click(&mut w, &mut p, 77, (12, 63, 12), 1);
        assert_eq!(left, 1, "not used up");
        assert_eq!(w.get_block(12, 64, 12), 0, "1.6.4 puts no button on a floor");
    }
}

#[test]
fn a_floor_button_drops_when_its_block_goes_and_a_ceiling_one_when_its_ceiling_does() {
    let (mut w, mut p) = plateau(only(&[FLOOR]));
    w.set_block_with_metadata(12, 63, 12, 1, 0, 3);
    click(&mut w, &mut p, 77, (12, 63, 12), 1);
    assert_eq!(w.get_block(12, 64, 12), 77);
    w.set_block_with_metadata(12, 63, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 64, 12), 0, "the floor went: the button is gone");
    w.set_block_with_metadata(12, 66, 12, 1, 0, 3);
    click(&mut w, &mut p, 143, (12, 66, 12), 0);
    assert_eq!(w.get_block(12, 65, 12), 143);
    w.set_block_with_metadata(12, 66, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 65, 12), 0, "the ceiling went");
    // a wall button keeps its own rule
    w.set_block_with_metadata(12, 64, 12, 1, 0, 3);
    click(&mut w, &mut p, 77, (12, 64, 12), 3);
    assert_eq!(w.get_block(12, 64, 13), 77);
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 64, 13), 0);
}

#[test]
fn the_boxes_and_the_signal_of_a_floor_button_follow_its_side() {
    let (mut w, mut p) = plateau(only(&[FLOOR]));
    click(&mut w, &mut p, 77, (12, 63, 12), 1);
    let m = w.get_block_metadata(12, 64, 12);
    assert_eq!(m, 5);
    // the ray box is the flat plate of the shape table
    let s = w.ray_extra_bounds(77, 12, 64, 12).expect("a button's box");
    assert_eq!(s, [0.3125, 0.0, 0.375, 0.6875, 0.125, 0.625]);
    // pressed (bit 8) it powers the block below it and nothing else strongly
    w.set_block_metadata(12, 64, 12, m | 8, 3);
    assert_eq!(w.block_signal(77, 12, 64, 12, 1, true), 15, "the block below");
    assert_eq!(w.block_signal(77, 12, 64, 12, 0, true), 0);
    assert_eq!(w.block_signal(77, 12, 64, 12, 3, false), 15, "weakly everywhere");
    // a ceiling button powers the block above it
    w.set_block_with_metadata(14, 66, 12, 1, 0, 3);
    click(&mut w, &mut p, 77, (14, 66, 12), 0);
    let m = w.get_block_metadata(14, 65, 12);
    assert_eq!(m, 7);
    w.set_block_metadata(14, 65, 12, m | 8, 3);
    assert_eq!(w.block_signal(77, 14, 65, 12, 0, true), 15);
    assert_eq!(w.block_signal(77, 14, 65, 12, 1, true), 0);
    // with the switch off a button already placed keeps working: the same box and signal (1.6.4 has no such metadata)
    w.backports = Backports::none();
    assert_eq!(w.block_signal(77, 14, 65, 12, 0, true), 15);
    assert_eq!(w.block_signal(77, 14, 65, 12, 1, true), 0);
    assert_eq!(w.ray_extra_bounds(77, 12, 64, 12).expect("a button's box (pressed)"), [0.3125, 0.0, 0.375, 0.6875, 0.0625, 0.625]);
}

#[test]
fn the_tops_of_fences_walls_and_standing_signs_carry_floor_buttons_and_levers() {
    for post in [85, 113, 139, 63] {
        for (item, who) in [(77, "button"), (143, "wooden button"), (69, "lever")] {
            let (mut w, mut p) = plateau(only(&[FLOOR, POSTS]));
            w.set_block_with_metadata(12, 64, 12, post, 0, 3);
            let (_, left) = click(&mut w, &mut p, item, (12, 64, 12), 1);
            assert_eq!(left, 0, "{who} on {post}");
            assert_eq!((w.get_block(12, 65, 12), w.get_block_metadata(12, 65, 12) & 7), (item, 5), "{who} on {post}");
            // breaking the post drops it
            w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
            assert_eq!(w.get_block(12, 65, 12), 0, "{who} on {post}: the post went");
        }
    }
}

#[test]
fn the_sides_of_posts_and_the_wall_sign_carry_nothing_and_the_switch_decides_the_top() {
    // tops only (answer 14): the side of a fence or a sign, and the wall sign's top, are refused
    let (mut w, mut p) = plateau(only(&[FLOOR, POSTS]));
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    for face in 2..=5 {
        for item in [77, 69] {
            let (_, left) = click(&mut w, &mut p, item, (12, 64, 12), face);
            assert_eq!(left, 1, "item {item} on a fence side {face}");
        }
    }
    w.set_block_with_metadata(14, 64, 12, 68, 2, 3);
    assert_eq!(click(&mut w, &mut p, 69, (14, 64, 12), 1).1, 1, "the wall sign is not a post");
    // buttons need the floor-buttons switch too; the lever only the post switch
    let (mut w, mut p) = plateau(only(&[POSTS]));
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, 77, (12, 64, 12), 1).1, 1, "no floor buttons: refused");
    assert_eq!(click(&mut w, &mut p, 69, (12, 64, 12), 1).1, 0, "a lever stands on the fence top");
    // switched off, 1.6.4: nothing on a fence top
    let (mut w, mut p) = plateau(only(&[FLOOR]));
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, 77, (12, 64, 12), 1).1, 1);
    assert_eq!(click(&mut w, &mut p, 69, (12, 64, 12), 1).1, 1);
    let (mut w, mut p) = plateau(Backports::none());
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, 69, (12, 64, 12), 1).1, 1);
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
fn a_lone_pane_or_bar_is_a_post_and_one_with_a_neighbour_is_not() {
    for id in [101, 102] {
        let (mut w, _) = plateau(only(&[Feature::PanePost]));
        w.set_block_with_metadata(12, 64, 12, id, 0, 3);
        assert_eq!(collisions(&mut w, 12, 64, 12), [[0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625]], "{id}: one 2 x 2 pixel post, full height");
        // the same pane with the switch off is the cross of two bars
        w.backports = Backports::none();
        assert_eq!(
            collisions(&mut w, 12, 64, 12),
            [[0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625], [0.4375, 0.0, 0.0, 0.5625, 1.0, 1.0]],
            "{id}: 1.6.4"
        );
        // a neighbour (the same pane, glass, a solid block) gives the arms of 1.6.4 on both sides of the switch
        for with in [only(&[Feature::PanePost]), Backports::none()] {
            for (nid, nx, nz) in [(id, 13, 12), (20, 11, 12), (1, 12, 13)] {
                w.backports = with;
                w.set_block_with_metadata(nx, 64, nz, nid, 0, 3);
                let on = collisions(&mut w, 12, 64, 12);
                w.backports = Backports::none();
                assert_eq!(on, collisions(&mut w, 12, 64, 12), "{id} next to {nid}");
                w.set_block_with_metadata(nx, 64, nz, 0, 0, 3);
            }
        }
    }
}

#[test]
fn the_ray_trace_of_a_lone_pane_or_bar_is_the_post_with_the_switch() {
    for id in [101, 102, 202] {
        let (mut w, _) = plateau(only(&[Feature::PanePost]));
        w.set_block_with_metadata(12, 64, 12, id, 0, 3);
        w.set_block_with_metadata(14, 64, 12, 1, 0, 3);
        // along x through the empty corner of the cell (z 12.1) to a block two cells on: the ray passes the post
        let along = |w: &mut World, z: f64| w.ray_trace((10.5, 64.5, z), (15.5, 64.5, z)).map(|h| (h.x, h.z, h.face));
        // straight down through the corner onto the plateau
        let down = |w: &mut World| w.ray_trace((12.1, 70.0, 12.1), (12.1, 62.0, 12.1)).map(|h| (h.x, h.y, h.z));
        assert_eq!(along(&mut w, 12.1), Some((14, 12, 4)), "{id}: on, the block behind");
        assert_eq!(down(&mut w), Some((12, 63, 12)), "{id}: on, the ground below");
        // through the post itself
        assert_eq!(along(&mut w, 12.5), Some((12, 12, 4)), "{id}: on, the post");
        assert_eq!(w.hit_chip_bounds(12, 64, 12), [0.4375, 0.0, 0.4375, 0.5625, 1.0, 0.5625], "{id}: the state box of the hit chips");
        // switch off: the cross of 1.6.4 is hit
        w.backports = Backports::none();
        assert_eq!(along(&mut w, 12.1), Some((12, 12, 4)), "{id}: off, the cross");
        assert_eq!(down(&mut w), Some((12, 64, 12)), "{id}: off, the cross from above");
        assert_eq!(w.hit_chip_bounds(12, 64, 12), [0.0, 0.0, 0.0, 1.0, 1.0, 1.0], "{id}: off, PaneBlock.updateShape gives a lone pane the whole cell");
    }
}

#[test]
fn the_ray_shape_of_a_pane_with_arms_is_the_same_on_both_sides_of_the_switch() {
    for id in [101, 102, 202] {
        // (neighbours as (dx, dz), the shape of PaneBlock.updateShape)
        type Case = (&'static [(i32, i32)], [f64; 6]);
        let cases: [Case; 4] = [
            (&[(1, 0)], [0.4375, 0.0, 0.4375, 1.0, 1.0, 0.5625]),
            (&[(1, 0), (-1, 0)], [0.0, 0.0, 0.4375, 1.0, 1.0, 0.5625]),
            (&[(0, 1)], [0.4375, 0.0, 0.4375, 0.5625, 1.0, 1.0]),
            (&[(1, 0), (0, 1)], [0.4375, 0.0, 0.4375, 1.0, 1.0, 1.0]),
        ];
        for (arms, want) in cases {
            for b in [only(&[Feature::PanePost]), Backports::none()] {
                let (mut w, _) = plateau(b);
                w.set_block_with_metadata(12, 64, 12, id, 0, 3);
                for (dx, dz) in arms {
                    w.set_block_with_metadata(12 + dx, 64, 12 + dz, 1, 0, 3);
                }
                assert_eq!(w.hit_chip_bounds(12, 64, 12), want, "{id} with {arms:?}");
            }
        }
    }
}

#[test]
fn a_second_minecart_goes_on_a_rail_that_has_one() {
    for (cart_item, creative) in [(328, false), (342, false), (343, false), (407, false), (408, false), (328, true)] {
        let (mut w, mut p) = plateau(only(&[Feature::CartStacking]));
        w.set_block_with_metadata(12, 64, 12, 66, 0, 3);
        let mut stack = ItemStack::new(328, 2, 0);
        assert!(w.minecart_item_use_on(&mut stack, 12, 64, 12));
        let carts = |w: &World| w.entity_map.values().filter(|e| matches!(e, Entity::Minecart(_))).count();
        assert_eq!(carts(&w), 1);
        let cart = w.entity_map.iter().find_map(|(k, e)| matches!(e, Entity::Minecart(_)).then_some(*k)).unwrap();
        let id = w.add_player_entity(Entity::Player(Box::new(p.clone())));
        p.base.id = id;
        p.abilities.creative_mode = creative;
        p.inventory.items[0] = Some(ItemStack::new(cart_item, 3, 0));
        p.selected_slot = 0;
        w.player_interact_entity(&mut p, cart);
        assert_eq!(carts(&w), 2, "item {cart_item}: a second cart stands on the rail");
        let held = p.inventory.items[0].as_ref().map(|s| s.size);
        assert_eq!(held, Some(if creative { 3 } else { 2 }), "item {cart_item}: one used up outside creative");
        assert_eq!(w.entity_map[&cart].base().rider, None, "nobody rides the cart that was clicked");
    }
}

#[test]
fn without_a_minecart_in_hand_or_the_switch_the_click_is_the_cart_s() {
    for (b, held) in [(only(&[Feature::CartStacking]), Some(ItemStack::new(280, 1, 0))), (only(&[Feature::CartStacking]), None), (Backports::none(), Some(ItemStack::new(328, 2, 0)))] {
        let (mut w, mut p) = plateau(b);
        w.set_block_with_metadata(12, 64, 12, 66, 0, 3);
        let mut stack = ItemStack::new(328, 2, 0);
        w.minecart_item_use_on(&mut stack, 12, 64, 12);
        let cart = w.entity_map.iter().find_map(|(k, e)| matches!(e, Entity::Minecart(_)).then_some(*k)).unwrap();
        let id = w.add_player_entity(Entity::Player(Box::new(p.clone())));
        p.base.id = id;
        p.inventory.items[0] = held.clone();
        p.selected_slot = 0;
        w.player_interact_entity(&mut p, cart);
        let carts = w.entity_map.values().filter(|e| matches!(e, Entity::Minecart(_))).count();
        assert_eq!(carts, 1, "no second cart");
        assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), held.map(|s| s.size), "nothing used up");
    }
}

#[test]
fn a_cart_off_the_rails_cannot_be_stacked() {
    let (mut w, mut p) = plateau(only(&[Feature::CartStacking]));
    let cart = w.add_entity_id(w.new_minecart(0, 12.5, 64.5, 12.5)).expect("a cart");
    let id = w.add_player_entity(Entity::Player(Box::new(p.clone())));
    p.base.id = id;
    p.inventory.items[0] = Some(ItemStack::new(328, 2, 0));
    p.selected_slot = 0;
    w.player_interact_entity(&mut p, cart);
    assert_eq!(w.entity_map.values().filter(|e| matches!(e, Entity::Minecart(_))).count(), 1);
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.size), Some(2));
}

fn spawner_type(w: &mut World, x: i32, y: i32, z: i32) -> String {
    match w.get_block_entity(x, y, z) {
        Some(crate::block_entity::BlockEntity::MobSpawner(s)) => s.entity_type.clone(),
        other => panic!("no spawner: {other:?}"),
    }
}

#[test]
fn a_spawn_egg_on_a_spawner_switches_its_mob_and_is_used_up_in_survival() {
    let (mut w, mut p) = plateau(only(&[Feature::EggSpawner]));
    w.log_changes = true;
    w.set_block_with_metadata(12, 64, 12, 52, 0, 3);
    assert_eq!(spawner_type(&mut w, 12, 64, 12), "Pig");
    w.changed_blocks.clear();
    let mut egg = ItemStack::new(383, 2, 50);
    assert!(w.spawn_egg_item_use_on(&p, &mut egg, 12, 64, 12, 1));
    assert_eq!(spawner_type(&mut w, 12, 64, 12), "Creeper");
    assert_eq!(egg.size, 1, "one egg used up in survival");
    assert_eq!(w.changed_blocks, [(12, 64, 12)], "the players are told (the block entity packet follows the block change)");
    assert!(w.entity_map.values().all(|e| !matches!(e, Entity::PathMob(_))), "nothing spawned");
    // the spawn data and the potentials are reset
    if let Some(crate::block_entity::BlockEntity::MobSpawner(s)) = w.get_block_entity(12, 64, 12) {
        assert!(s.next_entry.is_none() && s.potentials.is_none());
    }
    // creative keeps the egg
    p.abilities.creative_mode = true;
    let mut egg = ItemStack::new(383, 1, 61);
    assert!(w.spawn_egg_item_use_on(&p, &mut egg, 12, 64, 12, 3));
    assert_eq!(spawner_type(&mut w, 12, 64, 12), "Blaze");
    assert_eq!(egg.size, 1, "creative keeps it");
    // an egg that makes no mob (damage 0) is no use on a spawner and changes nothing
    let mut egg = ItemStack::new(383, 1, 0);
    w.spawn_egg_item_use_on(&p, &mut egg, 12, 64, 12, 1);
    assert_eq!(spawner_type(&mut w, 12, 64, 12), "Blaze");
}

#[test]
fn off_a_spawn_egg_on_a_spawner_spawns_the_mob_beside_it_as_in_1_6_4() {
    for b in [Backports::none(), only(&[Feature::DyeWool])] {
        let (mut w, p) = plateau(b);
        w.set_block_with_metadata(12, 64, 12, 52, 0, 3);
        let mut egg = ItemStack::new(383, 2, 50);
        assert!(w.spawn_egg_item_use_on(&p, &mut egg, 12, 64, 12, 1));
        assert_eq!(spawner_type(&mut w, 12, 64, 12), "Pig", "the spawner is as it was");
        assert_eq!(egg.size, 1);
        assert!(w.entity_map.values().any(|e| matches!(e, Entity::PathMob(_))), "the creeper stands above it");
    }
}

#[test]
fn the_crafting_grid_re_dyes_wool_and_carpet_only_with_the_switch() {
    let grid = |items: &[(i32, i32)]| -> Vec<Option<ItemStack>> {
        let mut g: Vec<Option<ItemStack>> = items.iter().map(|&(id, m)| Some(ItemStack::new(id, 1, m))).collect();
        g.resize(4, None);
        g
    };
    let (mut on, _) = plateau(only(&[Feature::DyeWool]));
    let (mut off, _) = plateau(Backports::none());
    // red wool and lime dye: lime wool; a carpet likewise
    let red_lime = [(35, 14), (351, 10)];
    let r = crate::crafting::result_in(2, 2, &mut grid(&red_lime), Some(&mut on));
    assert_eq!(r.map(|s| (s.id, s.size, s.metadata)), Some((35, 1, 5)));
    let r = crate::crafting::result_in(2, 2, &mut grid(&[(171, 14), (351, 10)]), Some(&mut on));
    assert_eq!(r.map(|s| (s.id, s.size, s.metadata)), Some((171, 1, 5)));
    assert!(crate::crafting::result_in(2, 2, &mut grid(&red_lime), Some(&mut off)).is_none(), "1.6.4 dyes white wool only");
    assert!(crate::crafting::result_in(2, 2, &mut grid(&red_lime), None).is_none(), "no world, no switch");
    // white wool and a dye is the vanilla recipe either way
    for w in [&mut on, &mut off] {
        let r = crate::crafting::result_in(2, 2, &mut grid(&[(35, 0), (351, 10)]), Some(w));
        assert_eq!(r.map(|s| (s.id, s.size, s.metadata)), Some((35, 1, 5)));
    }
    // the client's menu has no world: it takes the set its server announced
    let r = crate::bp_ext::render::scoped(only(&[Feature::DyeWool]), || crate::crafting::result_in(2, 2, &mut grid(&red_lime), None));
    assert_eq!(r.map(|s| (s.id, s.metadata)), Some((35, 5)));
}

#[test]
fn floor_and_ceiling_buttons_already_placed_stay_when_the_switch_goes_off() {
    for button in [77, 143] {
        let (mut w, mut p) = plateau(only(&[FLOOR]));
        click(&mut w, &mut p, button, (12, 63, 12), 1);
        w.set_block_with_metadata(14, 66, 12, 1, 0, 3);
        click(&mut w, &mut p, button, (14, 66, 12), 0);
        assert_eq!((w.get_block(12, 64, 12), w.get_block(14, 65, 12)), (button, button));
        w.backports = Backports::none();
        // neighbour updates around them (a block next to it changes; the block it is on is told too)
        w.update_neighbors(12, 63, 12, 1);
        w.update_neighbors(14, 66, 12, 1);
        w.set_block_with_metadata(13, 64, 12, 1, 0, 3);
        w.set_block_with_metadata(13, 65, 12, 1, 0, 3);
        assert_eq!((w.get_block(12, 64, 12), w.get_block(14, 65, 12)), (button, button), "they stay");
        // a ceiling button pressed powers the block above it
        let m = w.get_block_metadata(14, 65, 12);
        w.set_block_metadata(14, 65, 12, m | 8, 3);
        assert_eq!(w.block_signal(button, 14, 65, 12, 0, true), 15);
        // still held by their blocks
        w.set_block_with_metadata(12, 63, 12, 0, 0, 3);
        assert_eq!(w.get_block(12, 64, 12), 0, "the floor went: the button is gone");
        // and with the switch off no new one is made
        click(&mut w, &mut p, button, (12, 62, 12), 1);
        assert_ne!(w.get_block(12, 63, 12), button, "no floor button placed with the switch off");
    }
}

#[test]
fn levers_and_buttons_on_posts_stay_when_the_switch_goes_off_and_nothing_new_is_placed() {
    let (mut w, mut p) = plateau(only(&[FLOOR, POSTS]));
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    w.set_block_with_metadata(14, 64, 12, 139, 0, 3);
    click(&mut w, &mut p, 69, (12, 64, 12), 1);
    click(&mut w, &mut p, 77, (14, 64, 12), 1);
    assert_eq!((w.get_block(12, 65, 12), w.get_block(14, 65, 12)), (69, 77));
    w.backports = Backports::none();
    w.update_neighbors(12, 64, 12, 85);
    w.update_neighbors(14, 64, 12, 139);
    w.set_block_with_metadata(13, 65, 12, 1, 0, 3);
    assert_eq!((w.get_block(12, 65, 12), w.get_block(14, 65, 12)), (69, 77), "they stay");
    // the post going still takes them
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    assert_eq!(w.get_block(12, 65, 12), 0);
    // nothing new goes on a post with the switch off
    w.set_block_with_metadata(16, 64, 12, 85, 0, 3);
    assert_eq!(click(&mut w, &mut p, 69, (16, 64, 12), 1).1, 1);
}

#[test]
fn a_world_that_never_had_a_floor_button_is_1_6_4_s_with_the_switch_off() {
    // a button of metadata 5 or 0 put in by a command or a fuzz (not placed with the switch): 1.6.4's rules, so with no wall at all it drops
    let (mut w, _) = plateau(Backports::none());
    assert!(!w.bp_mounts_used);
    w.set_block_with_metadata(12, 64, 12, 77, 5, 3);
    w.update_neighbors(12, 63, 12, 1);
    assert_eq!(w.get_block(12, 64, 12), 0, "no wall: dropped as in 1.6.4");
    // and the same cell with the switch on holds on the floor
    let (mut w, _) = plateau(only(&[FLOOR]));
    w.set_block_with_metadata(12, 64, 12, 77, 5, 3);
    w.update_neighbors(12, 63, 12, 1);
    assert_eq!(w.get_block(12, 64, 12), 77);
}

#[test]
fn placing_one_makes_the_world_keep_them_and_a_post_lever_too() {
    let (mut w, mut p) = plateau(only(&[FLOOR, POSTS]));
    assert!(!w.bp_mounts_used);
    click(&mut w, &mut p, 77, (12, 63, 12), 1);
    assert!(w.bp_mounts_used, "a floor button was placed");
    let (mut w, mut p) = plateau(only(&[POSTS]));
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    click(&mut w, &mut p, 69, (12, 64, 12), 1);
    assert!(w.bp_mounts_used, "a lever on a fence");
    // an ordinary wall button or a lever on stone does not
    let (mut w, mut p) = plateau(only(&[FLOOR, POSTS]));
    click(&mut w, &mut p, 69, (12, 63, 12), 1);
    w.set_block_with_metadata(12, 64, 12, 1, 0, 3);
    click(&mut w, &mut p, 77, (12, 64, 12), 3);
    assert!(!w.bp_mounts_used);
}
