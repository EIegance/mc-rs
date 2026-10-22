//! The entity-metadata audit (docs/decisions/pending/entity-metadata-audit.md): what a `DataWatcher` packet (40) of another entity does
//! on the client, one test per gap that was found and fixed.

use super::entities::Entities;
use mc_core::entity::Entity;
use mc_core::world::World;
use mc_net::packets::{SyncedEntry, SyncedValue};

fn world() -> World {
    let mut w = World::new(true);
    for cx in 0..4 {
        for cz in 0..4 {
            w.insert_chunk(mc_core::chunk::Chunk::empty(cx, cz));
        }
    }
    w
}

fn byte(id: i32, v: i8) -> Option<Vec<Option<SyncedEntry>>> {
    Some(vec![Some(SyncedEntry { type_: 0, id, value: Some(SyncedValue::Byte(v)), dirty: true })])
}

fn int(id: i32, v: i32) -> Option<Vec<Option<SyncedEntry>>> {
    Some(vec![Some(SyncedEntry { type_: 2, id, value: Some(SyncedValue::Int(v)), dirty: true })])
}

fn player(e: &Entities, id: i32) -> &mc_core::entity::PlayerEntity {
    match &e.map[&id].entity {
        Entity::Player(p) => p,
        _ => panic!("a player"),
    }
}

/// `PlayerEntity.hidesCape()` of another player reads bit 1 of its synced byte 16 (`PlayerRenderer` draws the cape by it, and the
/// upside-down "Dinnerbone" / "Grumm" rule of `LivingEntityRenderer` asks it): it is in the spawn packet's data and in later packets.
#[test]
fn another_players_cape_bit_is_its_synced_byte_16() {
    let mut e = Entities::new();
    e.add_player(9, "Grumm", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &byte(16, 2));
    assert_eq!(player(&e, 9).player_flags, 2, "from the spawn packet");
    e.data(9, &byte(16, 0));
    assert_eq!(player(&e, 9).player_flags, 0, "and cleared by a data packet");
    e.data(9, &byte(16, 2));
    assert_eq!(player(&e, 9).player_flags, 2);
    // (a player of the scene tooling has no cape bit)
    let mut other = Entities::new();
    other.add_player(3, "Plain", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
    assert_eq!(player(&other, 3).player_flags, 0);
}

/// A sleeping player stays asleep when a data packet (a potion colour that ran out, the burning flag) rebuilds its body from the data:
/// the bed, the 0.2 box and the eye height are the state of `trySleep`, which no packet but animation 3 changes.
#[test]
fn a_sleeping_player_stays_in_bed_when_a_data_packet_comes() {
    let mut w = world();
    w.is_multiplayer = true;
    let mut e = Entities::new();
    e.add_player(9, "Sleeper", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
    if let Some(Entity::Player(p)) = e.map.get_mut(&9).map(|r| &mut r.entity) {
        w.player_try_sleep_client(p, 8, 64, 8);
    }
    assert!(player(&e, 9).living.sleeping);
    let at = (player(&e, 9).base.x, player(&e, 9).base.y, player(&e, 9).base.z);
    e.data(9, &int(7, 0x7CAFC6));
    e.tick(&mut w);
    let p = player(&e, 9);
    assert!(p.living.sleeping, "still asleep");
    assert_eq!(p.sleeping_pos, Some((8, 64, 8)), "in the same bed");
    assert_eq!((p.base.width, p.base.height, p.base.eye_height), (0.2, 0.2, 0.2), "the sleeper's box");
    assert_eq!((p.base.x, p.base.y, p.base.z), at, "at the pillow");
}

/// `Entity.isOnFire` reads the synced flag 0 on a client for every entity: a boat or a minecart that burns (lava) shows its flames.
#[test]
fn a_boat_and_a_minecart_burn_by_the_synced_flag() {
    let mut w = world();
    let mut e = Entities::new();
    assert!(e.add_object(7, 1, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
    assert!(e.add_object(8, 10, (9 * 32, 64 * 32, 9 * 32), 0, 0, (0, 0, 0), 0));
    for id in [7, 8] {
        assert!(!crate::entity_render::is_on_fire(&e.map[&id].entity), "{id}: not burning yet");
        e.data(id, &byte(0, 1));
        e.tick(&mut w);
        assert!(crate::entity_render::is_on_fire(&e.map[&id].entity), "{id}: burning by the flag");
        e.data(id, &byte(0, 0));
        e.tick(&mut w);
        assert!(!crate::entity_render::is_on_fire(&e.map[&id].entity), "{id}: out");
    }
}
