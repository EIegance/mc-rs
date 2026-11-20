//! DEEP-NO-PORTALS (`deep-no-portals`): no Nether portal is lit below y 0, and the Overworld's portal forcer never finds, builds or picks one there.
//! What must not break: a portal that already stands in the Deep keeps working, the search radius is the same, mobs and items are placed like
//! players, a portal on a chunk border is built, the End and the Nether (vanilla rows) do exactly what they did.
use super::portal::{PortalSubject, NETHER_PORTAL};
use super::*;
use crate::chunk::Chunk;
use crate::entity::{Entity, ItemEntity, MobKind, PathMob};

const OBSIDIAN: i32 = 49;

fn world(deep: bool, rules: DeepRules, load: i32) -> World {
    let mut w = World::new(true);
    if deep {
        w.set_bounds(mc_worldgen_config::WorldBounds::TALL);
    }
    w.set_deep_rules(rules);
    // (columns of chunks that are not loaded read as air: the forcer's 257 x 257 scan stays cheap)
    w.empty_for_missing = true;
    for cx in -load..=load {
        for cz in -load..=load {
            w.insert_chunk(Chunk::empty(cx, cz));
        }
    }
    w
}

/// An obsidian frame around the opening x..=x+1, y..=y+2 at z (the corners are left out as a player builds it), the opening filled with portal
/// blocks when `lit`, else with air.
fn build_portal(w: &mut World, x: i32, y: i32, z: i32, lit: bool) {
    for i in -1..=2 {
        for j in -1..=3 {
            let edge = i == -1 || i == 2 || j == -1 || j == 3;
            if (i != -1 && i != 2) || (j != -1 && j != 3) {
                w.set_block_with_metadata(x + i, y + j, z, if edge { OBSIDIAN } else if lit { NETHER_PORTAL } else { 0 }, 0, 2);
            }
        }
    }
}

fn slab(w: &mut World, y: i32, r: i32) {
    for x in -r..r {
        for z in -r..r {
            w.set_block_with_metadata(x, y, z, 1, 0, 2);
        }
    }
}

fn portal_blocks(w: &mut World, r: i32, y0: i32, y1: i32) -> Vec<(i32, i32, i32)> {
    let mut v = Vec::new();
    for x in -r..=r {
        for z in -r..=r {
            for y in y0..y1 {
                if w.get_block(x, y, z) == NETHER_PORTAL {
                    v.push((x, y, z));
                }
            }
        }
    }
    v
}

fn zombie(w: &mut World, x: f64, y: f64, z: f64) -> PathMob {
    let mut m = w.new_animal(MobKind::Zombie, x, y, z);
    World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, 0.0, 0.0);
    m
}

#[test]
fn no_portal_is_lit_below_y_zero_with_flint_or_fire() {
    for (y, rules, lit) in [(-30, DeepRules::ON, false), (-30, DeepRules::OFF, true), (-30, DeepRules { hunt: true, no_portals: false }, true), (0, DeepRules::ON, true), (20, DeepRules::ON, true)] {
        // flint and steel / fire placed in the opening: both end in `portal_create` (fire through `fire_on_added`)
        let mut w = world(true, rules, 1);
        build_portal(&mut w, 2, y, 2, false);
        assert_eq!(w.portal_create(2, y, 2), lit, "portal_create at y {y}, {rules:?}");
        assert_eq!(w.get_block(2, y, 2) == NETHER_PORTAL, lit);
        let mut w = world(true, rules, 1);
        build_portal(&mut w, 2, y, 2, false);
        w.set_block_with_metadata(2, y, 2, 51, 0, 2);
        w.fire_on_added(2, y, 2);
        assert_eq!(w.get_block(2, y, 2) == NETHER_PORTAL, lit, "fire at y {y}, {rules:?}");
    }
    // vanilla bounds: the rule on is the rule off
    for rules in [DeepRules::ON, DeepRules::OFF] {
        let mut w = world(false, rules, 1);
        build_portal(&mut w, 2, 40, 2, false);
        assert!(w.portal_create(2, 40, 2));
    }
}

/// A deep world with ground at y 60 and a lit portal in the Deep at (0, -40, 0): the way down an old world has.
fn old_world(rules: DeepRules) -> World {
    let mut w = world(true, rules, 4);
    slab(&mut w, 60, 24);
    build_portal(&mut w, 0, -40, 0, true);
    w
}

#[test]
fn the_nether_never_leads_to_a_portal_below_zero() {
    // off: the old Deep portal is the only one, so it takes the traveller
    let mut w = old_world(DeepRules { hunt: true, no_portals: false });
    let mut z = zombie(&mut w, 0.5, 61.0, 0.5);
    assert!(w.portal_find(&mut z, 0.5, 61.0, 0.5, 0.0));
    assert!(z.base.y < 0.0, "vanilla rules: placed at the Deep portal (y {})", z.base.y);

    // on: that portal is passed over, a new one is built on the ground (a spot within 16 blocks) and takes the traveller
    let mut w = old_world(DeepRules::ON);
    let mut z = zombie(&mut w, 0.5, 61.0, 0.5);
    assert!(!w.portal_find(&mut z, 0.5, 61.0, 0.5, 0.0), "the Deep portal is not picked");
    w.portal_on_dimension_changed(&mut z, 0.5, 61.0, 0.5, 0.0);
    assert!(z.base.y >= 60.0, "placed at the new portal (y {})", z.base.y);
    let above = portal_blocks(&mut w, 24, 0, 512);
    assert_eq!(above.len(), 6, "one new portal of 2 x 3 blocks at y >= 0: {above:?}");
    assert!(w.portal_log.contains(&"built"), "{:?}", w.portal_log);
    // the old portal stands as it was and still works for whoever walks in (blocks intact, nothing removed)
    assert_eq!(portal_blocks(&mut w, 2, -42, -36).len(), 6);
    // the cache never holds a Deep portal: after the new portal the same column finds it again
    let mut z2 = zombie(&mut w, 0.5, 61.0, 0.5);
    assert!(w.portal_find(&mut z2, 0.5, 61.0, 0.5, 0.0));
    assert!(z2.base.y >= 60.0);
}

#[test]
fn a_cached_deep_portal_is_dropped() {
    let mut w = old_world(DeepRules { hunt: true, no_portals: false });
    let mut z = zombie(&mut w, 0.5, 61.0, 0.5);
    assert!(w.portal_find(&mut z, 0.5, 61.0, 0.5, 0.0));
    assert!(!w.portal_forcer.cache.is_empty());
    // the rule comes on (a restart keeps no cache, but a live toggle in a test does): the cached Deep portal is not taken
    w.set_deep_rules(DeepRules::ON);
    let mut z = zombie(&mut w, 0.5, 61.0, 0.5);
    assert!(!w.portal_find(&mut z, 0.5, 61.0, 0.5, 0.0));
    assert!(w.portal_forcer.cache.values().all(|p| p.y >= 0));
}

#[test]
fn a_cave_below_zero_is_not_built_in_and_the_platform_comes_at_y_70() {
    // ground only at y -20 (a Deep floor); the traveller arrives at y 5
    for (rules, deep_portal) in [(DeepRules::OFF, true), (DeepRules::ON, false)] {
        let mut w = world(true, rules, 3);
        slab(&mut w, -20, 24);
        let mut z = zombie(&mut w, 0.5, 5.0, 0.5);
        w.portal_on_dimension_changed(&mut z, 0.5, 5.0, 0.5, 0.0);
        let down = !portal_blocks(&mut w, 24, -128, 0).is_empty();
        assert_eq!(down, deep_portal, "{rules:?}: a portal in the Deep cave {:?}", w.portal_log);
        if deep_portal {
            assert!(z.base.y < 0.0);
            assert!(w.portal_log.contains(&"built"));
        } else {
            assert!(z.base.y >= 70.0, "the platform of the fallback: y {}", z.base.y);
            assert!(w.portal_log.contains(&"built-platform"), "{:?}", w.portal_log);
        }
    }
}

#[test]
fn the_search_radius_is_the_same() {
    // a portal at y 70 whose opening is at x 127..=128 is inside the 128 block scan, one at 129..=130 is outside, with the rule on and off
    for rules in [DeepRules::ON, DeepRules::OFF] {
        let mut w = world(true, rules, 9);
        build_portal(&mut w, 127, 70, 0, true);
        let mut z = zombie(&mut w, 0.5, 70.0, 0.5);
        assert!(w.portal_find(&mut z, 0.5, 70.0, 0.5, 0.0), "{rules:?}: inside the radius");
        let mut w = world(true, rules, 9);
        build_portal(&mut w, 129, 70, 0, true);
        let mut z = zombie(&mut w, 0.5, 70.0, 0.5);
        assert!(!w.portal_find(&mut z, 0.5, 70.0, 0.5, 0.0), "{rules:?}: outside the radius");
    }
}

#[test]
fn items_and_mobs_are_placed_at_the_new_portal_like_players() {
    let mut w = old_world(DeepRules::ON);
    let mut item = ItemEntity::new(0.5, 61.0, 0.5, crate::item::ItemStack::new(4, 1, 0));
    w.portal_on_dimension_changed(&mut item, 0.5, 61.0, 0.5, 0.0);
    assert!(item.base_mut().y >= 60.0, "an item (y {})", item.base_mut().y);
    let mut z = zombie(&mut w, 0.5, 61.0, 0.5);
    w.portal_on_dimension_changed(&mut z, 0.5, 61.0, 0.5, 0.0);
    assert!(z.base.y >= 60.0, "a mob (y {})", z.base.y);
    let mut e = Entity::PathMob(Box::new(zombie(&mut w, 0.5, 61.0, 0.5)));
    w.portal_on_dimension_changed(&mut e, 0.5, 61.0, 0.5, 0.0);
    assert!(e.base().y >= 60.0);
    // (one portal for all three)
    assert_eq!(portal_blocks(&mut w, 24, 0, 512).len(), 6);
}

#[test]
fn a_portal_is_built_on_a_chunk_border() {
    let mut w = world(true, DeepRules::ON, 4);
    slab(&mut w, 60, 24);
    let mut z = zombie(&mut w, 15.9, 61.0, 15.9);
    w.portal_on_dimension_changed(&mut z, 15.9, 61.0, 15.9, 0.0);
    assert!(z.base.y >= 60.0);
    let found = portal_blocks(&mut w, 40, -128, 512);
    assert_eq!(found.len(), 6, "{found:?}");
    assert!(found.iter().all(|p| p.1 >= 0));
    let mut z2 = zombie(&mut w, 15.9, 61.0, 15.9);
    assert!(w.portal_find(&mut z2, 15.9, 61.0, 15.9, 0.0));
}

#[test]
fn the_end_and_the_nether_do_what_they_did() {
    // the End: the platform of obsidian two below the feet (y 48)
    let mut platforms = Vec::new();
    for rules in [DeepRules::ON, DeepRules::OFF] {
        let mut w = World::new(false);
        w.dimension = 1;
        w.set_deep_rules(rules);
        w.empty_for_missing = true;
        for cx in 5..=7 {
            for cz in -1..=1 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        let mut z = zombie(&mut w, 100.5, 50.0, 0.5);
        w.portal_on_dimension_changed(&mut z, 100.5, 50.0, 0.5, 0.0);
        let blocks: Vec<i32> = (-3..=3).flat_map(|dx| (-3..=3).map(move |dz| (dx, dz))).map(|(dx, dz)| w.get_block(100 + dx, 48, dz)).collect();
        platforms.push((z.base.x.to_bits(), z.base.y.to_bits(), z.base.z.to_bits(), blocks));
    }
    assert_eq!(platforms[0], platforms[1]);
    assert_eq!(platforms[0].3.iter().filter(|&&b| b == OBSIDIAN).count(), 25, "the 5 x 5 platform");

    // the Nether (rows 0..256, no sky): ground at y 40, the traveller at 41
    let mut out = Vec::new();
    for rules in [DeepRules::ON, DeepRules::OFF] {
        let mut w = World::new(false);
        w.dimension = -1;
        w.empty_for_missing = true;
        w.set_deep_rules(rules);
        for cx in -3..=3 {
            for cz in -3..=3 {
                w.insert_chunk(Chunk::empty(cx, cz));
            }
        }
        slab(&mut w, 40, 24);
        let mut z = zombie(&mut w, 0.5, 41.0, 0.5);
        w.portal_on_dimension_changed(&mut z, 0.5, 41.0, 0.5, 0.0);
        out.push((z.base.x.to_bits(), z.base.y.to_bits(), z.base.z.to_bits(), portal_blocks(&mut w, 24, 0, 128), w.portal_log.clone()));
    }
    assert_eq!(out[0], out[1]);
    assert_eq!(out[0].3.len(), 6);
}
