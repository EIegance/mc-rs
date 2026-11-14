//! FALLBACKS F4: a mob or an object of a kind this build does not know is drawn as a marker (the unknown icon as a dropped item), never skipped and never a crash.

use super::entities::{Entities, UNKNOWN_KIND};
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets::{SyncedEntry, SyncedValue};

const MARKER: i32 = crate::fallback_look::MARKER_ITEM;

fn world() -> World {
    let mut w = World::new(true);
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w
}

#[test]
fn an_unknown_mob_type_is_a_marker_at_its_place() {
    let mut e = Entities::new();
    assert!(e.add_mob(7, 250, (8 * 32, 40 * 32, 8 * 32), 0, 0, 0, &None), "drawn, not skipped");
    let r = &e.map[&7];
    assert_eq!(r.kind, UNKNOWN_KIND);
    assert!(!r.hidden);
    let Entity::Item(it) = &r.entity else { panic!("a marker is an item entity") };
    assert_eq!((it.stack.id, it.stack.size), (MARKER, 1));
    assert_eq!((it.base.x, it.base.y, it.base.z), (8.0, 40.0, 8.0));
    assert!(e.iter().any(|x| matches!(x, Entity::Item(_))), "it is in the list the renderer walks");
}

#[test]
fn an_unknown_object_type_is_a_marker_too() {
    let mut e = Entities::new();
    assert!(e.add_object(9, 111, (3 * 32, 20 * 32, 3 * 32), 0, 0, (0, 0, 0), 0));
    assert_eq!(e.map[&9].kind, UNKNOWN_KIND);
}

#[test]
fn known_kinds_are_not_markers() {
    let mut e = Entities::new();
    assert!(e.add_mob(1, 90, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &None));
    assert!(e.add_object(2, 50, (8 * 32, 4 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
    assert!(e.map.values().all(|r| r.kind != UNKNOWN_KIND));
}

#[test]
fn a_marker_stays_where_the_packets_put_it_and_survives_data_and_removal() {
    let mut w = world();
    let mut e = Entities::new();
    assert!(e.add_mob(7, 250, (8 * 32, 40 * 32, 8 * 32), 0, 0, 0, &None));
    // (the item tick would drop it to the ground: a marker is not ticked on its own)
    for _ in 0..40 {
        e.tick_items(&mut w);
    }
    assert_eq!(e.map[&7].entity.base().y, 40.0);
    // a data packet (entries of a mob this build does not know) neither rebuilds nor panics
    let entries = Some(vec![Some(SyncedEntry { type_: 0, id: 16, value: Some(SyncedValue::Byte(3)), dirty: true })]);
    e.data(7, &entries);
    assert_eq!(e.map[&7].kind, UNKNOWN_KIND);
    assert!(matches!(e.map[&7].entity, Entity::Item(_)));
    // the server moves it
    e.moved(&mut w, 7, (32, 0, 0), None);
    e.remove(7);
    assert!(e.map.is_empty());
}
