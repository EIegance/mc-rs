//! The backports of BP-10 on a world: the new-block base (a block of `bp_ext::blocks` places, ticks, breaks, saves and loads; the world stamp mask) and the
//! inverted daylight detector (205): the right-click swap with 151, its power curve, its drop. With the set empty every one of them is 1.6.4's.

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::Chunk;
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;
use crate::world::mining::BlockUse;
use mc_backports::{Backports, Feature};

const DETECTOR: i32 = 151;
const INVERTED: i32 = 205;

fn on() -> Backports {
    Backports::none().with(Feature::InvertedDetector, true)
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
            let mut c = Chunk::from_blocks(&blocks, cx, cz, true);
            // (open sky above the plateau: the air sections are fully lit, so a block change relights the cell to 15 as in a real world)
            for sy in 4..8 {
                let mut s = Section::new(sy * 16, true);
                s.sky_light.as_mut().unwrap().fill(0xFF);
                c.sections[sy as usize] = Some(Box::new(s));
            }
            c.populate_height_map(true);
            w.insert_chunk(c);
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

fn place(w: &mut World, id: i32, sky: i32) {
    assert!(w.set_block_with_metadata(2, 64, 2, id, 0, 3));
    w.set_light(LightType::Sky, 2, 64, 2, sky);
}

fn items(w: &World) -> Vec<(i32, i32)> {
    let mut v: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.stack.metadata)) } else { None }).collect();
    v.sort();
    v
}

#[test]
fn a_backport_block_places_ticks_and_is_a_block_entity_like_the_detector() {
    let (mut w, mut p) = plateau(on());
    assert_eq!(w.bp_blocks_used, 0, "nothing stored yet");
    // the item places (it is a registered, placeable block item) ...
    assert!(crate::world::mining::is_placeable_item(INVERTED) && World::can_place_id(INVERTED));
    let mut stack = ItemStack::new(INVERTED, 1, 0);
    assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 1.0, 0.5), "placed on the plateau");
    assert_eq!(stack.size, 0, "used up");
    assert_eq!(w.get_block(12, 64, 12), INVERTED);
    // ... with the block entity of the detector, and the stamp mask records it
    assert!(matches!(w.get_block_entity(12, 64, 12), Some(BlockEntity::DaylightDetector)));
    assert_eq!(w.bp_blocks_used, 1 << 5);
    assert_eq!(crate::bp_ext::blocks::stamp_keys(w.bp_blocks_used), ["inverted_daylight_detector"]);
    // the properties are answered from the second table
    assert_eq!(block::by_id(INVERTED).map(|b| b.class), Some("DaylightDetectorBlock"));
    assert!(block::has_block_entity(INVERTED) && block::opacity(INVERTED) == 0 && block::light(INVERTED) == 0);
    // its power is the metadata, no direct signal
    w.set_block_metadata(12, 64, 12, 9, 3);
    assert_eq!(w.get_signal(12, 64, 12, 1), 9);
    assert_eq!(w.get_direct_signal(12, 64, 12, 1), 0);
    // vanilla blocks leave the mask alone
    let (mut v, _) = plateau(Backports::none());
    v.set_block_with_metadata(3, 64, 3, DETECTOR, 0, 3);
    assert_eq!(v.bp_blocks_used, 0);
}

#[test]
fn the_block_survives_a_save_and_load_of_its_chunk() {
    let (mut w, _) = plateau(on());
    place(&mut w, INVERTED, 0);
    w.set_block_metadata(2, 64, 2, 7, 3);
    let level = w.chunk(0, 0).unwrap().write_nbt(0, true, &[]);
    let back = Chunk::load_level(level, 0, 0, true, &mut Vec::new()).expect("a valid chunk").expect("a chunk");
    assert_eq!((back.get_block(2, 64, 2), back.get_metadata(2, 64, 2)), (INVERTED, 7));
    assert!(matches!(back.block_entities.get(&crate::chunk::BlockPos { x: 2, y: 64, z: 2 }), Some(BlockEntity::DaylightDetector)));
    // the vanilla-only ids of the same chunk are as before
    assert_eq!(back.get_block(5, 10, 5), 1);
}

#[test]
fn a_right_click_turns_the_detector_inside_out_and_back() {
    let (mut w, _) = plateau(on());
    place(&mut w, DETECTOR, 15);
    w.day_time = 6000;
    w.daylight_update_output_state(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 15, "full sun at noon: the normal detector is at 15");
    // right-click: it is an inverted detector now and shows the dark side at once: 15 less the sky light there (the cell is in open sky)
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Used);
    let sky = w.get_light(LightType::Sky, 2, 64, 2);
    assert!((14..=15).contains(&sky), "open sky, whatever the engine made of the cell: {sky}");
    assert_eq!((w.get_block(2, 64, 2), w.get_block_metadata(2, 64, 2)), (INVERTED, 15 - sky));
    assert!(matches!(w.get_block_entity(2, 64, 2), Some(BlockEntity::DaylightDetector)));
    // again: normal, and the curve is 1.6.4's (noon, full sky light)
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Used);
    assert_eq!(w.get_block(2, 64, 2), DETECTOR);
    assert!((14..=15).contains(&w.get_block_metadata(2, 64, 2)));
    // the clicks went out to the clients as block changes
    assert!(w.changed_blocks.contains(&(2, 64, 2)));
}

#[test]
fn the_inverted_power_is_fifteen_less_the_sky_light_less_the_darkening_and_ticks_every_20_game_ticks() {
    let (mut w, _) = plateau(on());
    place(&mut w, INVERTED, 15);
    for (sky, darkening, want) in [(15, 0, 0), (0, 0, 15), (4, 0, 11), (15, 11, 11), (10, 3, 8), (2, 11, 15)] {
        w.set_light(LightType::Sky, 2, 64, 2, sky);
        w.ambient_darkness = darkening;
        // (the block entity ticks when the world time is a multiple of 20)
        w.time = 40;
        w.daylight_tick(2, 64, 2);
        assert_eq!(w.get_block_metadata(2, 64, 2), want, "sky {sky}, darkening {darkening}");
        // the sun's angle does not matter, unlike the normal detector's
        w.day_time = 18000;
    }
    // not on a multiple of 20: unchanged
    w.set_light(LightType::Sky, 2, 64, 2, 15);
    w.ambient_darkness = 0;
    w.time = 41;
    w.daylight_tick(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 15, "still the last value");
    // the normal detector keeps 1.6.4's curve: noon, full light = 15; midnight = 0
    place(&mut w, DETECTOR, 15);
    w.time = 60;
    w.day_time = 6000;
    w.daylight_tick(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 15);
    w.day_time = 18000;
    w.daylight_tick(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 0);
}

#[test]
fn an_inverted_detector_drops_a_normal_one() {
    let (mut w, _) = plateau(on());
    place(&mut w, INVERTED, 0);
    w.break_block(2, 64, 2);
    assert_eq!(w.get_block(2, 64, 2), 0);
    assert_eq!(items(&w), [(DETECTOR, 0)], "modern: one block, so the inverted one gives the normal item");
    // and the normal one gives itself
    let (mut v, _) = plateau(on());
    place(&mut v, DETECTOR, 0);
    v.break_block(2, 64, 2);
    assert_eq!(items(&v), [(DETECTOR, 0)]);
}

#[test]
fn with_the_switch_off_a_normal_detector_is_1_6_4s_and_an_inverted_one_in_the_world_keeps_working() {
    let (mut w, _) = plateau(Backports::none());
    place(&mut w, DETECTOR, 15);
    // 1.6.4: a right-click does nothing
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Nothing);
    assert_eq!(w.get_block(2, 64, 2), DETECTOR);
    // a world that has an inverted detector: it works (power, block entity, drop) and can be turned back
    place(&mut w, INVERTED, 0);
    w.time = 20;
    w.daylight_tick(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 15, "the dark side: 15");
    assert_eq!(w.get_signal(2, 64, 2, 1), 15);
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Used);
    assert_eq!(w.get_block(2, 64, 2), DETECTOR, "turned back");
    // and then it is vanilla again: no second swap
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Nothing);
    assert_eq!(w.get_block(2, 64, 2), DETECTOR);
    // an inverted one broken with the switch off still drops the normal item
    place(&mut w, INVERTED, 0);
    w.break_block(2, 64, 2);
    assert_eq!(items(&w), [(DETECTOR, 0)]);
}

#[test]
fn the_nether_and_the_end_keep_the_power_they_have() {
    // a dimension with no sky (`has_sky_light` false) never updates a detector, inverted or not
    let mut w = World::new(false);
    let blocks = vec![0u8; 16 * 16 * 256];
    w.insert_chunk(Chunk::from_blocks(&blocks, 0, 0, false));
    w.backports = on();
    assert!(w.set_block_with_metadata(2, 64, 2, INVERTED, 3, 3));
    w.time = 20;
    w.daylight_tick(2, 64, 2);
    assert_eq!(w.get_block_metadata(2, 64, 2), 3);
    assert_eq!(w.block_use(2, 64, 2, 0, 0.0, None), BlockUse::Used);
    assert_eq!((w.get_block(2, 64, 2), w.get_block_metadata(2, 64, 2)), (DETECTOR, 3));
}

#[test]
fn neighbour_updates_and_liquids_leave_the_block_alone() {
    let (mut w, _) = plateau(on());
    place(&mut w, INVERTED, 15);
    w.neighbor_changed(2, 64, 2, 1);
    w.set_block_with_metadata(2, 65, 2, 9, 0, 3);
    w.set_block_with_metadata(3, 64, 2, 9, 0, 3);
    assert_eq!(w.get_block(2, 64, 2), INVERTED);
    // tick the block (scheduled tick path)
    w.tick_block(INVERTED, 2, 64, 2, None);
    assert_eq!(w.get_block(2, 64, 2), INVERTED);
}
