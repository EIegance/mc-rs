//! The guard of `docs/extensions/fallbacks/SPEC.md`: a new non-vanilla id without a row fails here.

use super::*;
use crate::block;
use crate::item;

#[test]
fn every_registered_non_vanilla_block_has_a_row() {
    let mut missing = Vec::new();
    for id in (block::MAX_VANILLA_BLOCK_ID + 1)..4096 {
        if block::registered(id).is_some() && block_row(id).is_none() {
            missing.push(id);
        }
    }
    assert!(missing.is_empty(), "block ids without a row in fallback::BLOCKS (add the row in the same commit): {missing:?}");
}

#[test]
fn every_registered_non_vanilla_item_has_a_row() {
    let mut missing = Vec::new();
    for id in 0..=32000 {
        if item::registered(id).is_some() && !is_vanilla_item(id) && item_row(id).is_none() {
            missing.push(id);
        }
    }
    assert!(missing.is_empty(), "item ids without a row in fallback::ITEMS (add the row in the same commit): {missing:?}");
}

#[test]
fn rows_name_registered_ids_once_and_in_order() {
    for w in BLOCKS.windows(2) {
        assert!(w[0].id < w[1].id, "BLOCKS out of order at {}", w[1].id);
    }
    for w in ITEMS.windows(2) {
        assert!(w[0].id < w[1].id, "ITEMS out of order at {}", w[1].id);
    }
    for r in &BLOCKS {
        assert!(block::registered(r.id).is_some(), "stale block row {} ({})", r.id, r.key);
        assert!(r.id > block::MAX_VANILLA_BLOCK_ID);
    }
    for r in &ITEMS {
        assert!(item::registered(r.id).is_some() && !is_vanilla_item(r.id), "stale item row {} ({})", r.id, r.key);
    }
}

#[test]
fn stand_ins_are_vanilla() {
    for r in &BLOCKS {
        assert!((1..=block::MAX_VANILLA_BLOCK_ID).contains(&r.to), "{}: stand-in {} is not a vanilla block", r.key, r.to);
        assert!(block::registered(r.to).is_some());
        assert!(r.since > VANILLA_LEVEL);
    }
    for r in &ITEMS {
        assert!(r.to < 0 || is_vanilla_item(r.to), "{}: stand-in {} is not a vanilla item", r.key, r.to);
        assert!(!r.keep_tag, "{}: a vanilla client cannot read a custom tag", r.key);
    }
}

#[test]
fn block_items_stand_in_as_their_block() {
    for r in &BLOCKS {
        let it = item_row(r.id).unwrap_or_else(|| panic!("no item row for block {}", r.key));
        assert_eq!((it.to, it.since), (r.to, r.since), "{}", r.key);
    }
}

#[test]
fn windows_are_the_declared_ids() {
    assert_eq!(WINDOWS.map(|w| w.0), [crate::custom_art::WINDOW_EASEL - 1, crate::custom_art::WINDOW_EASEL, crate::custom_art::WINDOW_DISC_LATHE]);
    assert!(window_allowed(12, LEGACY_LEVEL) && !window_allowed(12, VANILLA_LEVEL));
    assert!(window_allowed(0, VANILLA_LEVEL), "a vanilla window type is always allowed");
    assert!(!window_allowed(14, LEGACY_LEVEL - 1));
}

#[test]
fn block_for_levels() {
    // the barrel: a chest, facing 0/1 -> 2, the rest kept
    assert_eq!(block_for(207, 0, VANILLA_LEVEL), (54, 2));
    assert_eq!(block_for(207, 1, LEGACY_LEVEL - 1), (54, 2));
    assert_eq!(block_for(207, 4, VANILLA_LEVEL), (54, 4));
    assert_eq!(block_for(207, 4, LEGACY_LEVEL), (207, 4));
    // the observer: a dispenser, the facing masked to 3 bits (a vertical one looking east or west, 6 / 7, keeps its front down / up)
    assert_eq!(block_for(203, 15, VANILLA_LEVEL), (23, 1));
    assert_eq!(block_for(203, 6, VANILLA_LEVEL), (23, 0));
    assert_eq!(block_for(203, 7, VANILLA_LEVEL), (23, 1));
    assert_eq!(block_for(203, 3, VANILLA_LEVEL), (23, 3));
}

#[test]
fn a_barrel_stand_in_stays_the_same_when_it_opens_and_closes() {
    // a barrel facing down or up is a chest facing north, closed (0, 1) or open (8, 9) alike: no flip on open / close
    for m in [0, 1, 8, 9] {
        assert_eq!(block_for(207, m, VANILLA_LEVEL), (54, 2), "barrel meta {m}");
    }
    assert_eq!(block_for(207, 4, VANILLA_LEVEL), (54, 4), "a barrel facing east, closed");
    assert_eq!(block_for(207, 8 | 4, VANILLA_LEVEL), (54, 4), "the same barrel, open");
    // stained glass colour goes
    assert_eq!(block_for(201, 11, VANILLA_LEVEL), (20, 0));
    // the Sonar is only unknown below its own level
    assert_eq!(block_for(240, 3, LEGACY_LEVEL), (25, 0));
    assert_eq!(block_for(240, 3, SONAR_LEVEL), (240, 3));
    // vanilla ids are never touched, at any level
    assert_eq!(block_for(1, 0, VANILLA_LEVEL), (1, 0));
    assert_eq!(block_for(173, 0, VANILLA_LEVEL), (173, 0));
    assert_eq!(block_for(0, 0, VANILLA_LEVEL), (0, 0));
}

#[test]
fn nothing_changes_at_the_top_level() {
    for r in &BLOCKS {
        assert_eq!(block_for(r.id, 5, max_since()), (r.id, 5), "{}", r.key);
    }
    for r in &ITEMS {
        assert_eq!(item_for(r.id, 5, max_since()), ItemFor::Same, "{}", r.key);
    }
    for w in WINDOWS {
        assert!(window_allowed(w.0, max_since()));
    }
}

#[test]
fn placeholder_ids_are_bedrock_below_the_floor() {
    // 241 and 4095 are registered by nothing
    assert!(is_placeholder_block(241) && is_placeholder_block(4095));
    assert!(!is_placeholder_block(240) && !is_placeholder_block(173) && !is_placeholder_block(4096) && !is_placeholder_block(-3));
    assert_eq!(block_for(241, 2, LEGACY_LEVEL), (PLACEHOLDER_STAND_IN, 0));
    assert_eq!(block_for(241, 2, FLOOR_LEVEL), (241, 2));
    assert!(is_placeholder_item(2350) && is_placeholder_item(241) && !is_placeholder_item(2400) && !is_placeholder_item(2256));
    assert!(!is_placeholder_item(1000), "a vanilla gap keeps vanilla behaviour");
    assert_eq!(item_for(2350, 7, LEGACY_LEVEL), ItemFor::As { id: PLACEHOLDER_STAND_IN, damage: 0, keep_tag: false });
    assert_eq!(item_for(2350, 7, FLOOR_LEVEL), ItemFor::Same);
}

#[test]
fn item_for_substitutes_and_drops_the_damage() {
    assert_eq!(item_for(2401, 3, VANILLA_LEVEL), ItemFor::As { id: 2256, damage: 0, keep_tag: false });
    assert_eq!(item_for(201, 14, VANILLA_LEVEL), ItemFor::As { id: 20, damage: 0, keep_tag: false });
    assert_eq!(item_for(2400, 0, LEGACY_LEVEL), ItemFor::Same);
    assert_eq!(item_for(276, 9, VANILLA_LEVEL), ItemFor::Same);
}

#[test]
fn world_rows_declare_stand_ins_for_unknown_ids() {
    let _g = super::ROWS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    // ids no build registers; the rows are process-wide, so this is the only test that sets them (and it clears them at the end)
    assert_eq!(block_for(3990, 1, LEGACY_LEVEL), (PLACEHOLDER_STAND_IN, 0));
    set_world_rows(vec![BlockFallback { id: 3990, key: "x", since: FLOOR_LEVEL + 5, to: 98, meta: Meta::Zero }]);
    assert_eq!(block_for(3990, 1, FLOOR_LEVEL), (98, 0), "the world's stand-in, not bedrock");
    assert_eq!(block_for(3990, 1, FLOOR_LEVEL + 5), (3990, 1), "a client that knows it gets the raw id");
    assert_eq!(block_for(3991, 1, LEGACY_LEVEL), (PLACEHOLDER_STAND_IN, 0));
    // a world row never overrides a built-in row
    set_world_rows(vec![BlockFallback { id: 207, key: "x", since: 99, to: 1, meta: Meta::Zero }]);
    assert_eq!(block_for(207, 4, VANILLA_LEVEL), (54, 4));
    set_world_rows(Vec::new());
    assert!(world_row(3990).is_none());
}

#[test]
fn client_level_inference() {
    assert_eq!(client_level(Some(FLOOR_LEVEL), false, false, false), FLOOR_LEVEL);
    assert_eq!(client_level(Some(5), true, true, true), 5, "what a client announces wins");
    assert_eq!(client_level(None, false, false, false), VANILLA_LEVEL);
    assert_eq!(client_level(None, true, true, false), LEGACY_LEVEL);
    assert_eq!(client_level(None, true, false, false), VANILLA_LEVEL, "audit 1115 #3: Ext without Vox lacks the VOX blocks");
    assert_eq!(client_level(None, false, true, false), VANILLA_LEVEL);
    assert_eq!(client_level(None, true, true, true), SONAR_LEVEL);
    assert_eq!(client_level(None, false, false, true), SONAR_LEVEL);
}

#[test]
fn the_strip_routines_read_the_table() {
    assert_eq!(stand_in_block(240), Some(25));
    assert_eq!(stand_in_block(232), Some(58));
    assert_eq!(stand_in_block(233), Some(84));
    assert_eq!(stand_in_block(1), None);
    assert_eq!(stand_in_item(2400), Some(321));
    assert_eq!(stand_in_item(2402), Some(2256));
    assert_eq!(stand_in_item(276), None);
    assert_eq!(crate::sonar::strip_block(240), Some(SONAR_STAND_IN));
    assert_eq!(crate::custom_art::strip::strip_block(233), Some(84));
}

#[test]
fn the_unknown_block_cannot_be_broken_or_pushed() {
    let b = &UNKNOWN_BLOCK;
    assert!(b.mining_time < 0.0, "hardness -1: unbreakable in survival");
    assert_eq!(b.blast_resistance, 6_000_000.0);
    assert_eq!(b.piston_move_behavior, 2);
    assert!(b.solid_render && b.is_solid && b.is_cube && b.opacity == 255);
    assert!(!b.has_block_entity && !b.ticks_randomly && !b.is_signal_source && b.light == 0);
    let b = unknown_block_for(241).unwrap();
    assert_eq!((b.id, b.mining_time), (241, -1.0));
    assert_eq!(unknown_block_for(4095).unwrap().id, 4095);
    assert!(unknown_block_for(173).is_none() && unknown_block_for(4096).is_none() && unknown_block_for(-1).is_none());
    let i = unknown_item_for(2350);
    assert_eq!((i.id, i.max_stack_size, i.has_custom_data), (2350, 64, true));
    assert_eq!(unknown_item_name(2350), "Unknown item 2350");
}

#[test]
fn the_unknown_sprite_is_opaque_with_a_magenta_question_mark() {
    let px = unknown_sprite();
    assert_eq!(px.len(), 16 * 16 * 4);
    assert!(px.chunks(4).all(|p| p[3] == 255));
    let magenta = px.chunks(4).filter(|p| p[..3] == [0xE6, 0x2B, 0xE6]).count();
    // 5x7 glyph (rows .###. #...# ....# ..##. ..#.. ..... ..#..) has 3+2+1+2+1+0+1 = 10 lit cells, each 2x2 pixels
    assert_eq!(magenta, 4 * 10, "the glyph's lit cells");
    assert_eq!(px[..3], [0x5A, 0x5A, 0x5A], "the rim");
    assert_eq!(UNKNOWN_SPRITE, "mcrs_unknown");
}

#[test]
fn entities_and_block_entities_are_classified() {
    let mut e = Entity::Hanging(crate::entity::HangingEntity::bare(true, 1));
    assert_eq!(entity_fallback(&e), EntityFallback::Vanilla);
    if let Entity::Hanging(h) = &mut e {
        let art = crate::custom_art::tag::PaintingTag { hash: String::new(), w: 1, h: 1, title: String::new(), author: String::new(), clear: false };
        h.kind = HangingKind::CustomPainting { art };
    }
    assert_eq!(entity_fallback(&e), EntityFallback::Marker);
    assert_eq!(mob_fallback(MobKind::Villager), EntityFallback::Vanilla);
    assert_eq!(be_fallback(&BlockEntity::Sonar(Default::default())), BeFallback::Drop);
    assert_eq!(be_fallback(&BlockEntity::DaylightDetector), BeFallback::Vanilla);
}
