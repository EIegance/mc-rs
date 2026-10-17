//! The custom name of a mob the server told about (synced data 10, the name, and 11, "always show it") reaches the client's mob:
//! the name tag (`MobRenderer.shouldRenderNameTag`) reads `hasCustomName()`, `getCustomNameVisibility()` and the targeted entity.

use super::entities::Entities;
use mc_core::entity::{Entity, PathMob};
use mc_core::world::World;
use mc_jvm::JString;
use mc_net::packets::{SyncedEntry, SyncedValue};

const PIG: i32 = 90;
const BAT: i32 = 65;
const WITHER: i32 = 64;

fn world() -> World {
    let mut w = World::new(true);
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w
}

fn data(entries: &[(i32, SyncedValue)]) -> Option<Vec<Option<SyncedEntry>>> {
    Some(
        entries
            .iter()
            .map(|(id, v)| {
                let type_ = match v {
                    SyncedValue::Byte(_) => 0,
                    SyncedValue::Int(_) => 2,
                    SyncedValue::Str(_) => 4,
                    _ => 0,
                };
                Some(SyncedEntry { type_, id: *id, value: Some(v.clone()), dirty: true })
            })
            .collect(),
    )
}

fn name(s: &str) -> SyncedValue {
    SyncedValue::Str(JString::from(s))
}

fn living(e: &Entities, id: i32) -> (String, bool) {
    match &e.map[&id].entity {
        Entity::PathMob(PathMob { living: l, .. }) => (l.custom_name.to_string(), l.custom_name_visible),
        Entity::Bat(b) => (b.living.custom_name.to_string(), b.living.custom_name_visible),
        _ => panic!("a mob"),
    }
}

#[test]
fn a_mob_spawned_with_a_name_has_it_and_the_flag_as_sent() {
    let mut e = Entities::new();
    assert!(e.add_mob(5, PIG, (256, 128, 256), 0, 0, 0, &data(&[(10, name("Bessie")), (11, SyncedValue::Byte(0))])));
    assert_eq!(living(&e, 5), ("Bessie".to_string(), false));
    assert!(e.add_mob(6, PIG, (256, 128, 256), 0, 0, 0, &data(&[(10, name("Daisy")), (11, SyncedValue::Byte(1))])));
    assert_eq!(living(&e, 6), ("Daisy".to_string(), true));
}

#[test]
fn a_name_tag_used_on_a_mob_arrives_in_a_data_packet() {
    let mut w = world();
    let mut e = Entities::new();
    assert!(e.add_mob(5, PIG, (256, 128, 256), 0, 0, 0, &data(&[])));
    assert_eq!(living(&e, 5), (String::new(), false));
    // the name tag item: `setCustomName` only (the flag stays off)
    e.data(5, &data(&[(10, name("Wilbur"))]));
    e.tick(&mut w);
    assert_eq!(living(&e, 5), ("Wilbur".to_string(), false));
    // the flag later (a command or another client's NBT)
    e.data(5, &data(&[(11, SyncedValue::Byte(1))]));
    assert_eq!(living(&e, 5), ("Wilbur".to_string(), true));
    // the flag is true only for 1
    e.data(5, &data(&[(11, SyncedValue::Byte(2))]));
    assert_eq!(living(&e, 5), ("Wilbur".to_string(), false));
}

#[test]
fn the_flag_without_a_name_is_kept() {
    let mut e = Entities::new();
    assert!(e.add_mob(5, PIG, (256, 128, 256), 0, 0, 0, &data(&[(11, SyncedValue::Byte(1))])));
    assert_eq!(living(&e, 5), (String::new(), true));
}

#[test]
fn a_bat_and_a_wither_take_the_name_too() {
    let mut e = Entities::new();
    assert!(e.add_mob(5, BAT, (256, 128, 256), 0, 0, 0, &data(&[(10, name("Bruce")), (11, SyncedValue::Byte(1))])));
    assert_eq!(living(&e, 5), ("Bruce".to_string(), true));
    assert!(e.add_mob(6, WITHER, (256, 128, 256), 0, 0, 0, &data(&[])));
    e.data(6, &data(&[(10, name("Withy")), (11, SyncedValue::Byte(1))]));
    assert_eq!(living(&e, 6), ("Withy".to_string(), true));
    e.data(6, &data(&[(11, SyncedValue::Byte(0))]));
    assert_eq!(living(&e, 6), ("Withy".to_string(), false));
    e.data(6, &data(&[(11, SyncedValue::Byte(2))]));
    assert_eq!(living(&e, 6), ("Withy".to_string(), false));
}
