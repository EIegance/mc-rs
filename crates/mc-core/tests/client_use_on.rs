//! P8-6b: the held item's `useOn` / `startUsing` on a CLIENT world (`world.isMultiplayer`), item by item as the vanilla classes read:
//! what the client changes itself (block, stack) and what it leaves to the server's answer.

use mc_core::chunk::Chunk;
use mc_core::entity::{Aabb, PlayerEntity};
use mc_core::item::ItemStack;
use mc_core::world::World;

const STONE: i32 = 1;
const GRASS: i32 = 2;
const FARMLAND: i32 = 60;

/// A client world with a stone floor up to y 63 (the top face at y 64) and a survival player at (8.5, 64, 8.5) looking south (yaw 0).
fn setup() -> (World, PlayerEntity) {
    let mut w = World::new(true);
    w.log_changes = false;
    w.empty_for_missing = true;
    w.is_multiplayer = true;
    w.item_random = Some(mc_jvm::JavaRandom::new(7));
    let mut blocks = vec![0u8; 16 * 16 * 128];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = STONE as u8;
            }
        }
    }
    for cx in -1..=1 {
        for cz in -1..=1 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    p.base.eye_height = 1.62;
    p.base.set_position(8.5, 64.0, 8.5);
    (w, p)
}

/// `ItemStack.useOn(player, world, x, y, z, face, ...)` of one fresh stack of `id` / `damage` on (x, y, z), face `face`; the answer and the stack.
fn use_on(w: &mut World, p: &mut PlayerEntity, id: i32, size: i32, damage: i32, at: (i32, i32, i32), face: i32) -> (bool, ItemStack) {
    let mut st = ItemStack::new(id, size, damage);
    let took = w.client_item_use_on(p, &mut st, at.0, at.1, at.2, face, (0.5, 1.0, 0.5), &[], &[p.base.shape], &[]);
    (took, st)
}

#[test]
fn a_door_is_placed_here_and_one_less_is_left() {
    let (mut w, mut p) = setup();
    let (took, st) = use_on(&mut w, &mut p, 324, 1, 0, (12, 63, 12), 1);
    assert!(took);
    assert_eq!(st.size, 0);
    assert_eq!((w.get_block(12, 64, 12), w.get_block(12, 65, 12)), (64, 64));
    // the top half has the 8 bit; the lower one the facing of the player's yaw 0: (floor(180 * 4 / 360 - 0.5) & 3) = 1
    assert_eq!(w.get_block_metadata(12, 64, 12), 1);
    assert_eq!(w.get_block_metadata(12, 65, 12) & 8, 8);
    // the iron door; and no room above: refused, the stack as it was
    let (took, st) = use_on(&mut w, &mut p, 330, 1, 0, (14, 63, 12), 1);
    assert!(took && st.size == 0 && w.get_block(14, 64, 12) == 71);
    w.set_block_with_metadata(10, 65, 12, STONE, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 324, 1, 0, (10, 63, 12), 1);
    assert!(!took && st.size == 1 && w.get_block(10, 64, 12) == 0);
    // not on a side face
    let (took, _) = use_on(&mut w, &mut p, 324, 1, 0, (12, 63, 12), 2);
    assert!(!took);
}

#[test]
fn a_sign_is_taken_by_the_click_and_everything_else_comes_from_the_server() {
    let (mut w, mut p) = setup();
    let (took, st) = use_on(&mut w, &mut p, 323, 4, 0, (12, 63, 12), 1);
    assert!(took, "SignItem.useOn: canBePlaced, then `if (world.isMultiplayer) return true`");
    assert_eq!((st.size, w.get_block(12, 64, 12)), (4, 0), "no block and the same count here");
    // the bottom face and a block that is not solid are refused before
    assert!(!use_on(&mut w, &mut p, 323, 4, 0, (12, 63, 12), 0).0);
    assert!(!use_on(&mut w, &mut p, 323, 4, 0, (12, 70, 12), 1).0);
    // a cell that cannot take it (a stone in it)
    w.set_block_with_metadata(14, 64, 12, STONE, 0, 3);
    assert!(!use_on(&mut w, &mut p, 323, 4, 0, (14, 63, 12), 1).0);
}

#[test]
fn seeds_are_planted_at_once_on_their_soil_only() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(12, 63, 12, FARMLAND, 7, 3);
    for (id, plant) in [(295, 59), (361, 104), (362, 105), (391, 141), (392, 142)] {
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let (took, st) = use_on(&mut w, &mut p, id, 3, 0, (12, 63, 12), 1);
        assert!(took && st.size == 2, "{id}");
        assert_eq!(w.get_block(12, 64, 12), plant, "{id}");
    }
    // nether wart wants soul sand; the wrong soil, the side of the farmland and a taken cell are all false
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    assert!(!use_on(&mut w, &mut p, 372, 3, 0, (12, 63, 12), 1).0);
    w.set_block_with_metadata(14, 63, 12, 88, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 372, 3, 0, (14, 63, 12), 1);
    assert!(took && st.size == 2 && w.get_block(14, 64, 12) == 115);
    assert!(!use_on(&mut w, &mut p, 295, 3, 0, (12, 63, 12), 2).0);
    w.set_block_with_metadata(12, 64, 12, 59, 0, 3);
    assert!(!use_on(&mut w, &mut p, 295, 3, 0, (12, 63, 12), 1).0);
}

#[test]
fn the_items_that_place_next_to_the_face_count_the_player_in_the_cell() {
    let (mut w, mut p) = setup();
    // redstone dust: true and one less on stone
    let (took, st) = use_on(&mut w, &mut p, 331, 2, 0, (12, 63, 12), 1);
    assert!(took && st.size == 1 && w.get_block(12, 64, 12) == 55);
    // a repeater / comparator / cake: PlaceableItem, true whether placed or not
    for (id, block) in [(356, 93), (404, 149), (354, 92)] {
        let (took, st) = use_on(&mut w, &mut p, id, 2, 0, (14, 63, 12), 1);
        assert!(took && st.size == 1 && w.get_block(14, 64, 12) == block, "{id}");
        w.set_block_with_metadata(14, 64, 12, 0, 0, 3);
    }
    // canPlace(.., null, stack): the player's own box counts for a block with a collision box (the cake)
    let (took, st) = use_on(&mut w, &mut p, 354, 1, 0, (8, 63, 8), 1);
    assert!(took && st.size == 1 && w.get_block(8, 64, 8) == 0, "a cake into the player's own cell is not placed, and still counts as used");
    // reeds with no water beside the sand: not placed, true all the same
    w.set_block_with_metadata(16, 63, 12, 12, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 338, 2, 0, (16, 63, 12), 1);
    assert!(took && st.size == 2 && w.get_block(16, 64, 12) == 0);
    w.set_block_with_metadata(17, 63, 12, 9, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 338, 2, 0, (16, 63, 12), 1);
    assert!(took && st.size == 1 && w.get_block(16, 64, 12) == 83);
}

#[test]
fn flint_and_steel_lights_the_fire_and_wears_but_not_in_creative() {
    let (mut w, mut p) = setup();
    let (took, st) = use_on(&mut w, &mut p, 259, 1, 0, (12, 63, 12), 1);
    assert!(took && w.get_block(12, 64, 12) == 51);
    assert_eq!((st.size, st.metadata), (1, 1), "ItemStack.takeDamageAndBreak(1)");
    // the sound plays on this side (the click's own `playSound`)
    p.abilities.creative_mode = true;
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 259, 1, 0, (12, 63, 12), 1);
    assert!(took && w.get_block(12, 64, 12) == 51 && st.metadata == 0);
    // a fire charge leaves it to the server (and uses nothing here)
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    p.abilities.creative_mode = false;
    let (took, st) = use_on(&mut w, &mut p, 385, 3, 0, (12, 63, 12), 1);
    assert!(took && st.size == 3 && w.get_block(12, 64, 12) == 0);
}

#[test]
fn a_hoe_takes_the_click_but_the_farmland_and_its_sound_come_from_the_server() {
    let (mut w, mut p) = setup();
    w.log_sounds = true;
    w.set_block_with_metadata(12, 63, 12, GRASS, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 290, 1, 0, (12, 63, 12), 1);
    assert!(took, "HoeItem.useOn: `if (world.isMultiplayer) return true` after the (client-silent) sound");
    assert_eq!((w.get_block(12, 63, 12), st.metadata), (GRASS, 0));
    assert!(w.heard.is_empty(), "the 6-argument playSound is silent on a client; the server's packet 62 is heard");
    // the bottom face, stone, or a block above: false
    assert!(!use_on(&mut w, &mut p, 290, 1, 0, (12, 63, 12), 0).0);
    assert!(!use_on(&mut w, &mut p, 290, 1, 0, (14, 63, 12), 1).0);
}

#[test]
fn bone_meal_takes_the_click_for_what_it_fertilizes_and_changes_nothing_here() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(12, 63, 12, GRASS, 0, 3);
    w.log_sounds = true;
    let (took, st) = use_on(&mut w, &mut p, 351, 5, 15, (12, 63, 12), 1);
    assert!(took && st.size == 5 && w.get_block(12, 64, 12) == 0, "grass: true, no tall grass here, no item used");
    assert!(w.heard.iter().all(|e| !matches!(e, mc_core::world::EntityEvent::WorldEvent { event: 2005, .. })), "the happy villagers come from the server's event");
    w.set_block_with_metadata(14, 64, 12, 6, 0, 3);
    assert!(use_on(&mut w, &mut p, 351, 5, 15, (14, 64, 12), 1).0, "a sapling");
    w.set_block_with_metadata(16, 64, 12, 59, 7, 3);
    assert!(!use_on(&mut w, &mut p, 351, 5, 15, (16, 64, 12), 1).0, "a ripe wheat");
    w.set_block_with_metadata(16, 64, 12, 59, 3, 3);
    let (took, st) = use_on(&mut w, &mut p, 351, 5, 15, (16, 64, 12), 1);
    assert!(took && st.size == 5 && w.get_block_metadata(16, 64, 12) == 3);
    assert!(!use_on(&mut w, &mut p, 351, 5, 15, (8, 63, 8), 1).0, "stone");
    for mushroom in [39, 40] {
        w.set_block_with_metadata(18, 64, 12, mushroom, 0, 3);
        let (took, st) = use_on(&mut w, &mut p, 351, 5, 15, (18, 64, 12), 1);
        assert!(took && st.size == 5 && w.get_block(18, 64, 12) == mushroom, "mushroom {mushroom}: true, nothing grown here");
    }
}

#[test]
fn cocoa_beans_go_on_the_side_of_a_jungle_log_only() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(12, 64, 12, 17, 3, 3);
    let (took, st) = use_on(&mut w, &mut p, 351, 3, 3, (12, 64, 12), 4);
    assert!(took && st.size == 2 && w.get_block(11, 64, 12) == 127);
    // the top, a plain oak log, and (a taken cell) all refuse or take without using
    assert!(!use_on(&mut w, &mut p, 351, 3, 3, (12, 64, 12), 1).0);
    w.set_block_with_metadata(14, 64, 12, 17, 0, 3);
    assert!(!use_on(&mut w, &mut p, 351, 3, 3, (14, 64, 12), 4).0);
    let (took, st) = use_on(&mut w, &mut p, 351, 3, 3, (12, 64, 12), 4);
    assert!(took && st.size == 3, "the cell has a cocoa: true, nothing used");
}

#[test]
fn a_minecart_on_a_rail_is_used_up_here_and_added_by_the_server() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(12, 64, 12, 66, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 328, 1, 0, (12, 64, 12), 1);
    assert!(took && st.size == 0);
    assert!(!use_on(&mut w, &mut p, 328, 1, 0, (12, 63, 12), 1).0);
}

#[test]
fn a_skull_is_set_on_the_floor_and_no_wither_is_built_here() {
    let (mut w, mut p) = setup();
    let (took, st) = use_on(&mut w, &mut p, 397, 2, 1, (12, 63, 12), 1);
    assert!(took && st.size == 1 && w.get_block(12, 64, 12) == 144);
    // (SkullBlock.trySpawn: `!world.isMultiplayer`) a wither pattern is left alone
    w.set_block_with_metadata(16, 63, 12, 88, 0, 3);
    w.set_block_with_metadata(16, 64, 12, 88, 0, 3);
    w.set_block_with_metadata(15, 64, 12, 88, 0, 3);
    w.set_block_with_metadata(17, 64, 12, 88, 0, 3);
    w.difficulty = 2;
    let (took, _) = use_on(&mut w, &mut p, 397, 2, 1, (16, 64, 12), 1);
    assert!(took && w.get_block(16, 65, 12) == 144);
    assert_eq!(w.get_block(16, 64, 12), 88);
}

#[test]
fn what_the_server_does_and_the_client_only_agrees_to() {
    let (mut w, mut p) = setup();
    // a bed, a spawn egg and a fire charge are true before anything else, a lead only for a fence, a disc only into an empty jukebox,
    // an eye only into an empty frame, a firework is false
    for id in [355, 383, 385] {
        let (took, st) = use_on(&mut w, &mut p, id, 2, 0, (12, 63, 12), 1);
        assert!(took && st.size == 2, "{id}");
    }
    assert!(!use_on(&mut w, &mut p, 420, 2, 0, (12, 63, 12), 1).0);
    w.set_block_with_metadata(12, 64, 12, 85, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 420, 2, 0, (12, 64, 12), 1);
    assert!(took && st.size == 2);
    assert!(!use_on(&mut w, &mut p, 2256, 1, 0, (12, 63, 12), 1).0);
    w.set_block_with_metadata(14, 64, 12, 84, 0, 3);
    assert!(use_on(&mut w, &mut p, 2256, 1, 0, (14, 64, 12), 1).0);
    w.set_block_with_metadata(14, 64, 12, 84, 1, 3);
    assert!(!use_on(&mut w, &mut p, 2256, 1, 0, (14, 64, 12), 1).0);
    w.set_block_with_metadata(16, 64, 12, 120, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 381, 3, 0, (16, 64, 12), 1);
    assert!(took && st.size == 3 && w.get_block_metadata(16, 64, 12) == 0);
    w.set_block_with_metadata(16, 64, 12, 120, 4, 3);
    assert!(!use_on(&mut w, &mut p, 381, 3, 0, (16, 64, 12), 1).0);
    assert!(!use_on(&mut w, &mut p, 401, 3, 0, (12, 63, 12), 1).0);
    // the tools and food have the default `Item.useOn`
    for id in [267, 297, 373, 346] {
        assert!(!use_on(&mut w, &mut p, id, 1, 0, (12, 63, 12), 1).0, "{id}");
    }
}

#[test]
fn a_painting_or_a_frame_is_used_up_when_it_could_hang_and_the_hanging_ones_in_the_way_count() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(12, 65, 12, STONE, 0, 3);
    for id in [321, 389] {
        let mut st = ItemStack::new(id, 3, 0);
        // on the east side of the stone: the entity would hang in the cell (13, 65, 12)
        let took = w.client_item_use_on(&mut p, &mut st, 12, 65, 12, 5, (0.5, 0.5, 0.5), &[], &[], &[]);
        assert!(took && st.size == 2, "{id}");
        // a hanging entity's box in the way: used for nothing (true, the same count)
        let way = Aabb { min_x: 12.9, min_y: 65.0, min_z: 12.0, max_x: 13.1, max_y: 66.0, max_z: 13.0 };
        let mut st = ItemStack::new(id, 3, 0);
        let took = w.client_item_use_on(&mut p, &mut st, 12, 65, 12, 5, (0.5, 0.5, 0.5), &[], &[], &[way]);
        assert!(took && st.size == 3, "{id}");
        // the top and bottom faces are refused
        assert!(!w.client_item_use_on(&mut p, &mut st, 12, 65, 12, 1, (0.5, 0.5, 0.5), &[], &[], &[]));
    }
    assert_eq!(w.entity_map.len(), 0, "no entity is added to the client's world");
}

#[test]
fn a_bucket_takes_and_pours_water_on_the_client_world_and_a_lily_pad_floats() {
    let (mut w, mut p) = setup();
    // looking straight down at a water source (the player floats over it: the target is the first block under the eyes)
    p.base.set_position(8.5, 68.5, 8.5);
    p.living.pitch = 90.0;
    p.living.last_pitch = 90.0;
    p.living.last_x = 8.5;
    p.living.last_y = 68.5;
    p.living.last_z = 8.5;
    p.living.last_yaw = p.base.yaw;
    w.set_block_with_metadata(8, 63, 8, 9, 0, 3);
    let sel = p.selected_slot as usize;
    p.inventory.items[sel] = Some(ItemStack::new(325, 1, 0));
    assert!(w.player_use_bucket(&mut p));
    assert_eq!(w.get_block(8, 63, 8), 0, "the source is removed here at once");
    assert_eq!(p.inventory.items[sel].as_ref().map(|s| (s.id, s.size)), Some((326, 1)), "the last bucket turns into the full one");
    // the full bucket pours it back against the face looked at: the stone floor's top is the cell (8, 64, 8)
    p.inventory.items[sel] = Some(ItemStack::new(326, 1, 0));
    w.set_block_with_metadata(8, 63, 8, STONE, 0, 3);
    assert!(w.player_use_bucket(&mut p));
    assert_eq!(w.get_block(8, 64, 8), 8, "flowing water source");
    assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.id), Some(325), "an empty bucket in the hand");
    // a lily pad on still water
    w.set_block_with_metadata(8, 64, 8, 0, 0, 3);
    w.set_block_with_metadata(8, 63, 8, 9, 0, 3);
    p.inventory.items[sel] = Some(ItemStack::new(111, 4, 0));
    assert!(w.player_use_lily_pad(&mut p));
    assert_eq!(w.get_block(8, 64, 8), 111);
    assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.size), Some(3));
}

#[test]
fn a_boat_is_used_up_without_a_boat_in_the_client_world_and_an_entity_in_the_way_stops_it() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(8, 63, 8, 9, 0, 3);
    p.base.set_position(8.5, 68.5, 8.5);
    p.living.pitch = 90.0;
    p.living.last_pitch = 90.0;
    p.living.last_x = 8.5;
    p.living.last_y = 68.5;
    p.living.last_z = 8.5;
    p.living.last_yaw = p.base.yaw;
    let sel = p.selected_slot as usize;
    p.inventory.items[sel] = Some(ItemStack::new(333, 2, 0));
    // an entity of the server sits where the boat would: nothing is used
    let chicken = Aabb { min_x: 8.2, min_y: 64.0, min_z: 8.2, max_x: 8.8, max_y: 64.7, max_z: 8.8 };
    assert!(!w.player_use_boat_among(&mut p, &[(chicken, false)]));
    assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.size), Some(2));
    assert!(w.player_use_boat_among(&mut p, &[]));
    assert_eq!(p.inventory.items[sel].as_ref().map(|s| s.size), Some(1));
    assert_eq!(w.entity_map.len(), 0, "`if (!world.isMultiplayer) world.addEntity(boat)`");
}

#[test]
fn a_lily_pad_cannot_be_set_into_the_water_cell_beside_a_block_and_the_click_falls_through() {
    let (mut w, mut p) = setup();
    // water in the top layer of the floor, a stone beside it: the click on the stone's west face asks for the water cell, whose floor is stone
    w.set_block_with_metadata(12, 63, 12, 9, 0, 3);
    let (took, st) = use_on(&mut w, &mut p, 111, 4, 0, (13, 63, 12), 4);
    assert!(!took, "LilyPadBlock.canBePlaced wants water under the cell");
    assert_eq!((st.size, w.get_block(12, 63, 12)), (4, 9));
}

#[test]
fn a_string_is_placed_unpressed_and_never_pressed_by_the_client() {
    // TripwireBlock.onBlockAdded does not press, onEntityCollision is `!isMultiplayer`: the server's block change presses it
    let (mut w, mut p) = setup();
    let (took, _) = use_on(&mut w, &mut p, 287, 3, 0, (8, 63, 8), 1);
    assert!(took && w.get_block(8, 64, 8) == 132);
    assert_eq!(w.get_block_metadata(8, 64, 8) & 1, 0);
}

#[test]
fn a_bucket_of_water_in_the_nether_fizzles_with_eight_puffs_of_smoke_on_the_client() {
    let (mut w, mut p) = setup();
    w.yeets_water = true;
    let sel = p.selected_slot as usize;
    p.base.set_position(8.5, 68.5, 8.5);
    p.living.pitch = 90.0;
    p.living.last_pitch = 90.0;
    p.living.last_x = 8.5;
    p.living.last_y = 68.5;
    p.living.last_z = 8.5;
    p.living.last_yaw = p.base.yaw;
    p.inventory.items[sel] = Some(ItemStack::new(326, 1, 0));
    assert!(w.player_use_bucket(&mut p));
    assert_eq!(w.get_block(8, 64, 8), 0, "no water is set");
    assert_eq!(w.client_particles.len(), 8);
    for q in &w.client_particles {
        assert_eq!(q.name, "largesmoke");
        assert!((8.0..9.0).contains(&q.pos.0) && (64.0..65.0).contains(&q.pos.1) && (8.0..9.0).contains(&q.pos.2), "{:?}", q.pos);
    }
}

#[test]
fn a_boat_is_not_stopped_by_an_entity_without_collision_around_the_spot() {
    let (mut w, mut p) = setup();
    w.set_block_with_metadata(8, 63, 8, 9, 0, 3);
    p.base.set_position(8.5, 68.5, 8.5);
    p.living.pitch = 90.0;
    p.living.last_pitch = 90.0;
    p.living.last_x = 8.5;
    p.living.last_y = 68.5;
    p.living.last_z = 8.5;
    p.living.last_yaw = p.base.yaw;
    let sel = p.selected_slot as usize;
    p.inventory.items[sel] = Some(ItemStack::new(333, 2, 0));
    // an item entity lying on the bottom of the pool: around the point the ray ended at, below the boat
    let item = Aabb { min_x: 8.2, min_y: 63.5, min_z: 8.2, max_x: 8.8, max_y: 63.95, max_z: 8.8 };
    assert!(w.player_use_boat_among(&mut p, &[(item, false)]), "hasCollision is false: it is not an entity at the eyes");
    p.inventory.items[sel] = Some(ItemStack::new(333, 2, 0));
    assert!(!w.player_use_boat_among(&mut p, &[(item, true)]), "an entity with collision around the spot stops the boat");
}

/// P7-5a: the client's own `useOn` makes no sound (`World.playSound(x, y, z, ...)` has the empty `WorldRenderer.playSound` as its listener on a
/// client; the placer hears the server's packet 62 once).
#[test]
fn a_placed_block_makes_no_sound_on_the_client_itself() {
    let (mut w, mut p) = setup();
    w.log_sounds = true;
    let (took, st) = use_on(&mut w, &mut p, STONE, 1, 0, (12, 63, 12), 1);
    assert!(took && st.size == 0 && w.get_block(12, 64, 12) == STONE);
    let sounds: Vec<_> = w.heard.iter().filter(|e| matches!(e, mc_core::world::EntityEvent::Sound { .. })).collect();
    assert!(sounds.is_empty(), "{sounds:?}");
    // a hoe on grass plays its step sound the same way
    w.set_block_with_metadata(14, 63, 14, GRASS, 0, 3);
    let (took, _) = use_on(&mut w, &mut p, 290, 1, 0, (14, 63, 14), 1);
    assert!(took);
    assert!(!w.heard.iter().any(|e| matches!(e, mc_core::world::EntityEvent::Sound { .. })), "{:?}", w.heard);
}

/// S3 (sound audit): `ClientPlayerInteractionManager.stopUsingHand` runs `player.stopUsingItem()` on the client after the packet, so a
/// released bow runs `BowItem.stopUsing` there: the wear (`takeDamageAndBreak`), the arrow taken from the inventory, a break heard by its
/// own player - and no arrow entity, no shot sound (`world.playSound((Entity)player, ...)` is silent, `addEntity` needs `!isMultiplayer`).
#[test]
fn a_bow_released_on_the_client_wears_takes_an_arrow_and_a_broken_one_is_heard() {
    let (mut w, mut p) = setup();
    w.log_sounds = true;
    let sounds = |w: &World| -> Vec<&'static str> { w.heard.iter().filter_map(|e| if let mc_core::world::EntityEvent::Sound { name, .. } = e { Some(*name) } else { None }).collect() };
    p.inventory.items[0] = Some(ItemStack::new(261, 1, 10));
    p.inventory.items[1] = Some(ItemStack::new(262, 3, 0));
    p.selected_slot = 0;
    p.item_in_use = Some(0);
    p.item_use_timer = 72000 - 20;
    let before = w.entity_map.len();
    w.player_client_stop_using_item(&mut p);
    assert_eq!(p.inventory.items[0].as_ref().map(|s| s.metadata), Some(11), "the bow wore by one");
    assert_eq!(p.inventory.items[1].as_ref().map(|s| s.size), Some(2), "an arrow went");
    assert_eq!(w.entity_map.len(), before, "`if (!world.isMultiplayer) world.addEntity(arrow)`");
    assert!(sounds(&w).is_empty(), "the shot's sound is the server's packet: {:?}", w.heard);
    assert!(p.item_in_use.is_none());
    // a draw too short to shoot does nothing
    p.item_in_use = Some(0);
    p.item_use_timer = 72000 - 1;
    w.player_client_stop_using_item(&mut p);
    assert_eq!((p.inventory.items[0].as_ref().map(|s| s.metadata), p.inventory.items[1].as_ref().map(|s| s.size)), (Some(11), Some(2)));
    // the last point of wear: the bow breaks and its player hears it
    p.inventory.items[0] = Some(ItemStack::new(261, 1, 384));
    p.item_in_use = Some(0);
    p.item_use_timer = 72000 - 20;
    w.player_client_stop_using_item(&mut p);
    assert!(p.inventory.items[0].is_none(), "a bow that broke leaves the hand");
    assert_eq!(sounds(&w), ["random.break"], "{:?}", w.heard);
    // creative: neither wear nor arrow
    w.heard.clear();
    p.abilities.creative_mode = true;
    p.inventory.items[0] = Some(ItemStack::new(261, 1, 384));
    p.item_in_use = Some(0);
    p.item_use_timer = 72000 - 20;
    w.player_client_stop_using_item(&mut p);
    assert_eq!((p.inventory.items[0].as_ref().map(|s| s.metadata), p.inventory.items[1].as_ref().map(|s| s.size)), (Some(384), Some(1)), "(the broken bow's release took the second arrow)");
    assert!(sounds(&w).is_empty());
}

/// S3 (sound audit): `FlintAndSteelItem.useOn` runs `stack.takeDamageAndBreak(1, player)` on the client too, and a stack that breaks is
/// `LivingEntity.onBrokenItem` -> `playSound("random.break", ...)` of the local player: `InputClientPlayerEntity.playSound` plays it (the
/// 7-argument `ClientWorld.playSound`), unlike the 6-argument `fire.ignite` of the same click (silent on a client).
#[test]
fn a_flint_and_steel_that_breaks_on_the_click_is_heard_by_its_own_player() {
    let (mut w, mut p) = setup();
    w.log_sounds = true;
    let (took, st) = use_on(&mut w, &mut p, 259, 1, 64, (12, 63, 12), 1);
    assert!(took && w.get_block(12, 64, 12) == 51);
    assert_eq!(st.size, 0, "it broke");
    let names: Vec<&str> = w.heard.iter().filter_map(|e| if let mc_core::world::EntityEvent::Sound { name, .. } = e { Some(*name) } else { None }).collect();
    assert_eq!(names, ["random.break"], "the ignite is the server's packet, the break is local: {:?}", w.heard);
}
