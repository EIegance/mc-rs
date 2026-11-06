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
    DiscTag { hash: HASH.into(), title: "T".into(), author: "A".into(), seconds: 100, signal, look: Default::default() }.to_stack()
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
fn a_right_click_opens_the_easel_and_the_lathe_and_the_art_items_do_nothing_on_a_block() {
    let (mut w, mut p) = plateau();
    w.set_block_with_metadata(12, 64, 12, EASEL, 0, 3);
    assert_eq!(w.block_use(12, 64, 12, 0, 0.0, Some(&mut p)), crate::world::mining::BlockUse::OpenEasel(12, 64, 12));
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
    let a = disc_stack(4);
    assert!(w.jukebox_insert(12, 64, 12, &a));
    assert_eq!(w.get_block_metadata(12, 64, 12), 1);
    match w.get_block_entity(12, 64, 12) {
        Some(BlockEntity::RecordPlayer(Some(r))) => assert_eq!(DiscTag::from_stack(r).map(|t| t.signal), Some(4)),
        other => panic!("{other:?}"),
    }
    let b = disc_stack(4);
    assert!(!w.jukebox_insert(12, 64, 12, &b), "full");
    assert!(!w.jukebox_insert(12, 63, 12, &b), "stone");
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

// ---------------------------------------------------------------------------------------------------------------- Custom Paintings (A3)

use crate::custom_art::tag::PaintingTag;
use crate::entity::HangingKind;

/// A wall of stone at z = 12 (x 8..=16, y 64..=70) on the plateau.
fn wall(w: &mut World) {
    for x in 8..=16 {
        for y in 64..=70 {
            w.set_block_with_metadata(x, y, 12, 1, 0, 3);
        }
    }
}

fn art(w: i32, h: i32) -> PaintingTag {
    PaintingTag { hash: HASH.into(), w, h, title: "Sunset".into(), author: "Steve".into(), clear: false }
}

fn hangers(w: &World) -> Vec<crate::entity::HangingEntity> {
    let mut v: Vec<_> = w.entity_map.values().filter_map(|e| if let Entity::Hanging(h) = e { Some(h.clone()) } else { None }).collect();
    v.sort_by_key(|h| h.base.id);
    v
}

fn painting_stack(t: &PaintingTag, n: i32) -> ItemStack {
    let mut s = t.to_stack();
    s.size = n;
    s
}

#[test]
fn a_custom_painting_hangs_exactly_its_art_on_a_wall_and_uses_one_item() {
    let (mut w, mut p) = plateau();
    wall(&mut w);
    for (size, click, face) in [((2, 1), (12, 66, 12), 3), ((1, 1), (10, 65, 12), 3), ((3, 2), (12, 67, 12), 3), ((4, 3), (12, 67, 12), 3), ((4, 4), (12, 67, 12), 3), ((3, 1), (12, 66, 12), 3), ((1, 3), (12, 67, 12), 3), ((3, 3), (12, 67, 12), 3)] {
        w.entity_map.clear();
        let t = art(size.0, size.1);
        let mut stack = painting_stack(&t, 3);
        assert!(w.block_item_use_on(&mut p, &mut stack, click.0, click.1, click.2, face, 0.5, 0.5, 1.0), "{size:?}");
        assert_eq!(stack.size, 2, "{size:?}: one used");
        let h = hangers(&w);
        assert_eq!(h.len(), 1, "{size:?}");
        match &h[0].kind {
            HangingKind::CustomPainting { art } => assert_eq!(art, &t),
            other => panic!("{other:?}"),
        }
        assert_eq!((h[0].width_px(), h[0].height_px(), h[0].dir), (size.0 * 16, size.1 * 16, 0), "{size:?}: the entity is the art's size");
        assert_eq!((h[0].block_x, h[0].block_y, h[0].block_z), click);
    }
}

/// EASEL-SHAPES: the odd sizes hang centred on the clicked block (a block each side), with a wall behind every block and no other hanging entity in the way.
#[test]
fn the_odd_sizes_hang_centred_and_follow_the_vanilla_wall_and_overlap_rules() {
    let (mut w, mut p) = plateau();
    wall(&mut w);
    for (size, click) in [((3, 1), (12, 66, 12)), ((1, 3), (12, 67, 12)), ((3, 3), (12, 67, 12))] {
        w.entity_map.clear();
        let mut stack = painting_stack(&art(size.0, size.1), 1);
        assert!(w.block_item_use_on(&mut p, &mut stack, click.0, click.1, click.2, 3, 0.5, 0.5, 1.0));
        let h = hangers(&w);
        assert_eq!((stack.size, h.len()), (0, 1), "{size:?}");
        // centred on the clicked block: the entity's middle is the block's middle across and up
        assert!((h[0].base.x - 12.5).abs() < 1e-6 && (h[0].base.y - (click.1 as f64 + 0.5)).abs() < 1e-6, "{size:?}: {} {}", h[0].base.x, h[0].base.y);
        let b = World::hanging_shape(&h[0]);
        assert!((b.max_x - b.min_x - (size.0 as f64 - 0.0625)).abs() < 1e-5 && (b.max_y - b.min_y - (size.1 as f64 - 0.0625)).abs() < 1e-5, "{size:?}: the box is the art's size less the vanilla margin");
    }
    // a hole in the wall behind any one block of a 3 x 3 refuses it (every one of the nine blocks, in turn)
    for (dx, dy) in (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (dx, dy))) {
        let (mut w, mut p) = plateau();
        wall(&mut w);
        w.set_block_with_metadata(12 + dx, 67 + dy, 12, 0, 0, 3);
        let mut stack = painting_stack(&art(3, 3), 1);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 67, 12, 3, 0.5, 0.5, 1.0));
        assert_eq!((stack.size, hangers(&w).len()), (1, 0), "no wall behind ({dx}, {dy})");
    }
    // the wall's edge: x 8..=16, so a 3 wide painting centred on 16 (or 8) is refused and one centred on 15 (or 9) hangs
    let (mut w, mut p) = plateau();
    wall(&mut w);
    for (cx, ok) in [(16, false), (8, false), (15, true), (9, true)] {
        let mut stack = painting_stack(&art(3, 1), 1);
        w.entity_map.clear();
        w.block_item_use_on(&mut p, &mut stack, cx, 66, 12, 3, 0.5, 0.5, 1.0);
        assert_eq!(hangers(&w).len(), usize::from(ok), "centred on {cx}");
    }
    // the top of the wall (y 64..=70): 3 tall centred on 70 is refused, on 69 hangs
    for (cy, ok) in [(70, false), (69, true), (64, false), (65, true)] {
        let mut stack = painting_stack(&art(1, 3), 1);
        w.entity_map.clear();
        w.block_item_use_on(&mut p, &mut stack, 12, cy, 12, 3, 0.5, 0.5, 1.0);
        assert_eq!(hangers(&w).len(), usize::from(ok), "centred on y {cy}");
    }
    // another hanging entity in the way refuses (a 3 x 3, then anything touching its area), but one next to it is fine. (1.6.4's own overlap test never fires
    // for two hangings on a wall, its boxes being inverted on the thin axis; a Custom Painting uses the boxes the right way round.)
    w.entity_map.clear();
    let mut first = painting_stack(&art(3, 3), 1);
    assert!(w.block_item_use_on(&mut p, &mut first, 11, 67, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!(hangers(&w).len(), 1);
    for (size, click) in [((1, 1), (11, 67, 12)), ((1, 1), (12, 68, 12)), ((3, 1), (13, 66, 12)), ((1, 3), (12, 67, 12)), ((3, 3), (13, 67, 12))] {
        let mut stack = painting_stack(&art(size.0, size.1), 1);
        w.block_item_use_on(&mut p, &mut stack, click.0, click.1, click.2, 3, 0.5, 0.5, 1.0);
        assert_eq!((stack.size, hangers(&w).len()), (1, 1), "{size:?} at {click:?} overlaps the first");
    }
    let mut beside = painting_stack(&art(3, 3), 1);
    assert!(w.block_item_use_on(&mut p, &mut beside, 14, 67, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!((beside.size, hangers(&w).len()), (0, 2), "a 3 x 3 right next to the first hangs");
}

#[test]
fn a_custom_painting_that_does_not_fit_or_has_no_art_is_not_placed() {
    let (mut w, mut p) = plateau();
    wall(&mut w);
    // 4 x 3 at the top edge of the wall: air above
    let t = art(4, 3);
    let mut stack = painting_stack(&t, 1);
    assert!(w.block_item_use_on(&mut p, &mut stack, 12, 70, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!((stack.size, hangers(&w).len()), (1, 0), "kept, nothing hangs");
    // 4 wide at the wall's end
    let mut stack = painting_stack(&art(4, 2), 1);
    assert!(w.block_item_use_on(&mut p, &mut stack, 16, 66, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!((stack.size, hangers(&w).len()), (1, 0), "past the wall's end");
    // the top and the bottom of a block, and a stack with no (or a bad) tag, do nothing
    for (face, stack) in [(1, painting_stack(&art(1, 1), 1)), (0, painting_stack(&art(1, 1), 1)), (3, ItemStack::new(CUSTOM_PAINTING, 1, 0))] {
        let mut stack = stack;
        w.block_item_use_on(&mut p, &mut stack, 12, 66, 12, face, 0.5, 0.5, 1.0);
        assert_eq!((stack.size, hangers(&w).len()), (1, 0), "face {face}");
    }
    let mut bad = painting_stack(&art(1, 1), 1);
    bad.nbt.as_mut().unwrap().get_compound_mut("CustomArt").unwrap().put("W", crate::nbt::Nbt::Int(9));
    assert!(!w.block_item_use_on(&mut p, &mut bad, 12, 66, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!(hangers(&w).len(), 0);
    // (the wall, the space and the other-hanging-entity checks are the vanilla ones, `hanging_can_survive_among`, unchanged)
}

#[test]
fn a_custom_painting_is_saved_with_its_art_and_loses_the_entity_if_the_tag_is_bad() {
    let (mut w, mut p) = plateau();
    wall(&mut w);
    let t = art(3, 2);
    let mut stack = painting_stack(&t, 1);
    assert!(w.block_item_use_on(&mut p, &mut stack, 12, 66, 12, 3, 0.5, 0.5, 1.0));
    let h = hangers(&w).remove(0);
    let saved = crate::entity_nbt::write_entity(&Entity::Hanging(h.clone())).expect("saved");
    assert!(saved.contains("CustomArt") && !saved.contains("Motive"), "the art instead of a motive");
    assert_eq!(saved.get_string("id").map(|s| s.to_string()), Some("Painting".to_string()));
    let Some(Entity::Hanging(back)) = w.read_entity(&saved) else { panic!("a hanging entity") };
    match &back.kind {
        HangingKind::CustomPainting { art } => assert_eq!(art, &t),
        other => panic!("{other:?}"),
    }
    assert_eq!((back.dir, back.block_x, back.block_y, back.block_z, back.width_px(), back.height_px()), (h.dir, h.block_x, h.block_y, h.block_z, 48, 32));
    assert_eq!((back.base.x, back.base.y, back.base.z), (h.base.x, h.base.y, h.base.z), "the same place on the wall");
    // a tag that fails its checks: the entity is not read (no panic)
    let mut broken = saved.clone();
    broken.get_compound_mut("CustomArt").unwrap().put("Hash", crate::nbt::Nbt::String(mc_jvm::JString::from("../../x")));
    assert!(w.read_entity(&broken).is_none());
    // a vanilla painting still saves and reads as before
    let mut vanilla = ItemStack::new(321, 1, 0);
    w.entity_map.clear();
    assert!(w.block_item_use_on(&mut p, &mut vanilla, 12, 66, 12, 3, 0.5, 0.5, 1.0));
    let v = hangers(&w).remove(0);
    let saved = crate::entity_nbt::write_entity(&Entity::Hanging(v)).expect("saved");
    assert!(saved.contains("Motive") && !saved.contains("CustomArt"));
}

#[test]
fn breaking_a_custom_painting_drops_the_item_with_its_art_and_a_creative_blow_drops_nothing() {
    for creative in [false, true] {
        let (mut w, mut p) = plateau();
        wall(&mut w);
        let t = art(2, 1);
        let mut stack = painting_stack(&t, 1);
        assert!(w.block_item_use_on(&mut p, &mut stack, 12, 66, 12, 3, 0.5, 0.5, 1.0));
        let id = hangers(&w)[0].base.id;
        p.abilities.creative_mode = creative;
        w.player_attack_hanging(&mut p, id);
        let items: Vec<ItemStack> = w.entity_map.values().filter_map(|e| if let Entity::Item(i) = e { Some(i.stack.clone()) } else { None }).collect();
        if creative {
            assert!(items.is_empty());
        } else {
            assert_eq!(items.len(), 1);
            assert_eq!((items[0].id, items[0].size), (CUSTOM_PAINTING, 1));
            assert_eq!(PaintingTag::from_stack(&items[0]), Some(t.clone()), "the art comes back with the item");
        }
        assert!(matches!(w.entity_map.get(&id), Some(Entity::Hanging(h)) if h.base.removed), "the entity is gone");
    }
}

#[test]
fn the_easel_and_the_lathe_can_be_aimed_at_clicked_and_broken_without_a_panic() {
    for id in [EASEL, DISC_LATHE] {
        let (mut w, mut p) = plateau();
        w.set_block_with_metadata(12, 64, 12, id, 2, 3);
        // the aim ray (dig, use, the outline) hits the full cube from every side
        for (from, to, face) in [((12.5, 66.0, 12.5), (12.5, 63.0, 12.5), 1), ((10.0, 64.5, 12.5), (14.0, 64.5, 12.5), 4), ((12.5, 64.5, 15.0), (12.5, 64.5, 10.0), 3)] {
            let hit = w.ray_trace(from, to).unwrap_or_else(|| panic!("id {id} {from:?}"));
            assert_eq!((hit.x, hit.y, hit.z, hit.face), (12, 64, 12, face), "id {id}");
        }
        assert!(w.collision_shape(id, 12, 64, 12).is_some(), "a solid cube");
        // a right-click, then breaking it by hand (the dig progress, the drop, the particles' source)
        let used = w.block_use(12, 64, 12, 1, 0.0, Some(&mut p));
        assert!(matches!(used, crate::world::mining::BlockUse::OpenEasel(..) | crate::world::mining::BlockUse::OpenDiscLathe(..)), "{used:?}");
        w.break_block(12, 64, 12);
        assert_eq!(w.get_block(12, 64, 12), 0);
        assert_eq!(dropped(&w), [(id, 1, 0)]);
        assert!(w.ray_trace((12.5, 66.0, 12.5), (12.5, 63.0, 12.5)).is_some_and(|h| h.y == 63), "the stone under it is hit now");
    }
}

/// A client world keeps the hanging entities the server told about outside its table (`others`); a Custom Painting is refused over any of them too, and over a
/// vanilla item frame, while the vanilla painting path is left as it was.
#[test]
fn a_custom_painting_is_refused_over_a_frame_and_a_boxed_other() {
    let (mut w, mut p) = plateau();
    wall(&mut w);
    // an item frame on the wall
    let mut frame = crate::entity::HangingEntity::bare(false, 1);
    (frame.block_x, frame.block_y, frame.block_z) = (13, 66, 12);
    frame.set_direction(0);
    assert!(matches!(frame.kind, HangingKind::ItemFrame { .. }));
    let frame_box = World::hanging_shape(&frame);
    w.add_entity(Entity::Hanging(frame));
    let mut stack = painting_stack(&art(3, 3), 1);
    assert!(w.block_item_use_on(&mut p, &mut stack, 12, 67, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!((stack.size, hangers(&w).len()), (1, 1), "the frame is in the 3 x 3's area");
    // a 1 x 1 beside the frame hangs
    let mut beside = painting_stack(&art(1, 1), 1);
    assert!(w.block_item_use_on(&mut p, &mut beside, 14, 66, 12, 3, 0.5, 0.5, 1.0));
    assert_eq!(hangers(&w).len(), 2);
    // the same through `others` (a client world whose table does not hold the frame)
    let (mut w2, mut p2) = plateau();
    wall(&mut w2);
    let mut stack = painting_stack(&art(1, 1), 1);
    assert!(w2.decoration_item_use_on_among(&mut p2, &mut stack, 13, 66, 12, 3, &[frame_box]));
    assert_eq!(stack.size, 1, "refused: a hanging entity of the server is there");
    assert!(w2.decoration_item_use_on_among(&mut p2, &mut stack, 14, 66, 12, 3, &[frame_box]));
    assert_eq!(stack.size, 0, "next to it is fine");
}
