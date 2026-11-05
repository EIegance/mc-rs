//! CUSTOM-ART A1 on a world: the Easel and the Disc Lathe place facing the player, break and drop themselves, survive a chunk reload, are inert on a
//! right-click; the art items do nothing when used; a Custom Disc goes into a jukebox and gives its stored comparator signal; the switch changes nothing
//! about a world that already has the blocks.

use super::*;
use crate::block_entity::BlockEntity;
use crate::chunk::Chunk;
use crate::custom_art::tag::DiscTag;
use crate::custom_art::{self, BLANK_DISC, CUSTOM_DISC, CUSTOM_PAINTING, DISC_LATHE, EASEL};
use crate::entity::{Entity, PlayerEntity};
use crate::item::ItemStack;

const HASH: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

/// A stone plateau (y 0..=63) over 3 x 3 chunks and a survival player at (8.5, 64, 8.5).
fn plateau() -> (World, PlayerEntity) {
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
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn dropped(w: &World) -> Vec<(i32, i32, i32)> {
    let mut v: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some((i.stack.id, i.stack.size, i.stack.metadata)) } else { None }).collect();
    v.sort();
    v
}

fn disc_stack(signal: i32) -> ItemStack {
    DiscTag { hash: HASH.into(), title: "T".into(), author: "A".into(), seconds: 100, signal }.to_stack()
}

#[test]
fn the_blocks_place_facing_the_player_with_the_switch_on_or_off() {
    for on in [false, true] {
        custom_art::scoped(on, || {
            let (mut w, mut p) = plateau();
            assert!(crate::world::mining::is_placeable_item(EASEL) && crate::world::mining::is_placeable_item(DISC_LATHE));
            // yaw 0 looks south: the front faces the player, i.e. north (2); 90 west -> east (3); 180 north -> south (0); 270 east -> west (1)
            for (id, yaw, want) in [(EASEL, 0.0, 2), (EASEL, 90.0, 3), (EASEL, 180.0, 0), (DISC_LATHE, 270.0, 1), (DISC_LATHE, 0.0, 2)] {
                World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, yaw, 0.0);
                w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
                let mut stack = ItemStack::new(id, 2, 0);
                assert!(w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 1.0, 0.5), "id {id} yaw {yaw}, switch {on}");
                assert_eq!((w.get_block(12, 64, 12), w.get_block_metadata(12, 64, 12)), (id, want), "id {id} yaw {yaw}");
                assert_eq!(stack.size, 1);
            }
            assert_eq!(w.bp_blocks_used, 0, "the backports' world stamp is not touched");
        });
    }
}

#[test]
fn the_blocks_break_and_drop_themselves() {
    let (mut w, _) = plateau();
    for (id, meta) in [(EASEL, 0), (EASEL, 3), (DISC_LATHE, 1)] {
        w.set_block_with_metadata(12, 64, 12, id, meta, 3);
        w.break_block(12, 64, 12);
        assert_eq!(w.get_block(12, 64, 12), 0, "gone");
        assert_eq!(dropped(&w), [(id, 1, 0)], "drops itself without its facing");
        w.entity_map.clear();
    }
}

#[test]
fn a_right_click_on_the_easel_does_nothing_yet_the_lathe_opens_and_the_art_items_are_inert() {
    let (mut w, mut p) = plateau();
    w.set_block_with_metadata(12, 64, 12, EASEL, 0, 3);
    assert!(matches!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), crate::world::mining::BlockUse::Nothing), "the Easel's window is A4");
    w.set_block_with_metadata(12, 64, 12, DISC_LATHE, 2, 3);
    assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), crate::world::mining::BlockUse::OpenDiscLathe(12, 64, 12));
    // the art items use on a block do nothing and are not consumed (the painting is A3, the discs go to a jukebox only)
    for mut stack in [ItemStack::new(CUSTOM_PAINTING, 1, 0), ItemStack::new(BLANK_DISC, 1, 0), disc_stack(5)] {
        w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
        let before = (w.get_block(12, 64, 12), stack.size);
        assert!(!w.block_item_use_on(&mut p, &mut stack, 12, 63, 12, 1, 0.5, 1.0, 0.5), "id {}", stack.id);
        assert_eq!((w.get_block(12, 64, 12), stack.size), before);
    }
    // using them in the air is not "not ported": the guard lets every id of the range through
    for id in 2400..=2419 {
        assert!(!crate::world::mining::use_not_ported(id), "{id}");
    }
}

#[test]
fn the_blocks_survive_a_chunk_save_and_load() {
    let (mut w, _) = plateau();
    w.set_block_with_metadata(12, 64, 12, EASEL, 2, 3);
    w.set_block_with_metadata(13, 64, 12, DISC_LATHE, 1, 3);
    let level = w.chunk(0, 0).expect("loaded").write_nbt(7, true, &[]);
    let mut root = crate::nbt::NbtCompound::new();
    root.put("Level", crate::nbt::Nbt::Compound(level));
    let back = Chunk::load_nbt(&root, 0, 0, true, &mut Vec::new()).expect("loads").expect("a chunk");
    assert_eq!((back.get_block(12, 64, 12), back.get_metadata(12, 64, 12)), (EASEL, 2));
    assert_eq!((back.get_block(13, 64, 12), back.get_metadata(13, 64, 12)), (DISC_LATHE, 1));
}

#[test]
fn a_custom_disc_goes_into_a_jukebox_and_gives_its_stored_comparator_signal() {
    let (mut w, mut p) = plateau();
    w.set_block_with_metadata(12, 64, 12, 84, 0, 3);
    w.set_block_with_metadata(11, 64, 12, 149, 3, 3);
    let comparator = |w: &mut World| {
        w.comparator_tick(149, 11, 64, 12);
        match w.get_block_entity(11, 64, 12) {
            Some(BlockEntity::Comparator(o)) => *o,
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(comparator(&mut w), 0, "an empty jukebox");
    let mut stack = disc_stack(9);
    assert!(w.music_disc_use_on(&mut stack, 12, 64, 12));
    assert_eq!(stack.size, 0);
    match w.get_block_entity(12, 64, 12) {
        Some(BlockEntity::RecordPlayer(Some(r))) => assert_eq!((r.id, DiscTag::from_stack(r).map(|t| t.signal)), (CUSTOM_DISC, Some(9)), "the tag travels with the record"),
        other => panic!("{other:?}"),
    }
    assert_eq!(comparator(&mut w), 9, "the stored signal, not 2402 + 1 - 2256");
    // a vanilla disc keeps 1.6.4's value
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    w.set_block_with_metadata(12, 64, 12, 84, 0, 3);
    let mut cat = ItemStack::new(2257, 1, 0);
    assert!(w.music_disc_use_on(&mut cat, 12, 64, 12));
    assert_eq!(comparator(&mut w), 2);
    // a broken disc tag still answers 1 and breaks nothing
    w.set_block_with_metadata(12, 64, 12, 0, 0, 3);
    w.set_block_with_metadata(12, 64, 12, 84, 0, 3);
    let mut bare = ItemStack::new(CUSTOM_DISC, 1, 0);
    assert!(w.music_disc_use_on(&mut bare, 12, 64, 12));
    assert_eq!(comparator(&mut w), 1);
    let _ = &mut p;
}

#[test]
fn jukebox_insert_is_the_one_way_in_and_refuses_a_full_jukebox_or_another_block() {
    let (mut w, _p) = plateau();
    w.set_block_with_metadata(12, 64, 12, 84, 0, 3);
    let mut a = disc_stack(4);
    assert!(w.jukebox_insert(&mut a, 12, 64, 12));
    assert_eq!((a.size, w.get_block_metadata(12, 64, 12)), (0, 1));
    // the event the server's disc playback listens for: 1005 with the Custom Disc's id
    assert!(w.entity_events.iter().any(|e| matches!(e, crate::world::EntityEvent::WorldEvent { event: 1005, data, .. } if *data == CUSTOM_DISC)));
    let mut b = disc_stack(4);
    assert!(!w.jukebox_insert(&mut b, 12, 64, 12), "full");
    assert_eq!(b.size, 1);
    assert!(!w.jukebox_insert(&mut b, 12, 63, 12), "stone");
    assert_eq!(b.size, 1);
}

#[test]
fn the_statistics_tables_do_not_grow() {
    for id in [EASEL, DISC_LATHE] {
        assert!(crate::stats::mined_stat(id).is_none(), "block {id}");
    }
    for id in [EASEL, DISC_LATHE, CUSTOM_PAINTING, BLANK_DISC, CUSTOM_DISC] {
        assert!(crate::stats::used_stat(id).is_none(), "item {id}");
    }
    assert!(crate::stats::used_stat(321).is_some() && crate::stats::mined_stat(58).is_some());
}
