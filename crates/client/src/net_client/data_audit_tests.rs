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

/// `RemoteClientPlayerEntity.tick` starts the use of the held item by the synced flag 4 and `PlayerEntity.tick` then throws the bits of
/// food every fourth tick of the last 25 (`onConsumeItem(stack, 5)`: `iconcrack_<id>` at the mouth, `y + 1.82` of a remote body); a bow
/// or a drink throws none; the server's sound is the only sound.
#[test]
fn another_player_eating_throws_bits_while_the_flag_is_set() {
    let mut w = world();
    let mut e = Entities::new();
    // bread (297) and a potion (373) held, a bow (261)
    for (id, held) in [(9, 297), (10, 373), (11, 261)] {
        e.add_player(id, "Eater", (8 * 32, 64 * 32, 8 * 32), 0, 0, held, &None);
    }
    for id in [9, 10, 11] {
        e.data(id, &byte(0, 16));
    }
    let bits = |e: &mut Entities, w: &mut World| e.tick(w).into_iter().filter(|p| p.name.starts_with("iconcrack")).collect::<Vec<_>>();
    // the tick that sees the flag starts the use (timer 32); the bites come when the timer reads 24, 20, ... 0
    assert!(bits(&mut e, &mut w).is_empty());
    let mut per_tick = Vec::new();
    for _ in 0..40 {
        per_tick.push(bits(&mut e, &mut w));
    }
    let counts: Vec<usize> = per_tick.iter().map(Vec::len).collect();
    assert_eq!(counts.iter().sum::<usize>(), 8 * 5, "eight bites of five, the bread's only: {counts:?}");
    assert!(counts.iter().enumerate().all(|(t, n)| *n == if [8, 12, 16, 20, 24, 28, 32, 36].contains(&t) { 5 } else { 0 }), "{counts:?}");
    for p in per_tick.iter().flatten() {
        assert_eq!(p.name, "iconcrack_297");
        let b = player(&e, 9).base.clone();
        // facing +z: 0.6 ahead, the eyes 1.82 over the feet and 0.3 to 0.9 under them
        assert!((p.pos.2 - b.z - 0.6).abs() < 0.2 && p.pos.1 >= b.y + 1.82 - 0.9 - 1e-9 && p.pos.1 <= b.y + 1.82 - 0.3 + 1e-9, "{:?}", p.pos);
    }
    // the flag going ends the use and the bites
    for id in [9, 10, 11] {
        e.data(id, &byte(0, 0));
    }
    // (`PlayerEntity.tick` still has the item in use in that tick - the timer reads -8, a bite - and `RemoteClientPlayerEntity.tick` lets go)
    assert_eq!(bits(&mut e, &mut w).len(), 5);
    assert_eq!(player(&e, 9).item_use_timer, 0);
    for _ in 0..8 {
        assert!(bits(&mut e, &mut w).is_empty());
    }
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

/// An angler's cast line (`fishingBobber`, the rod drawn cast) is not lost when a data packet (sprint, sneak, a potion colour) rebuilds
/// the player's body.
#[test]
fn a_remote_anglers_line_stays_cast_through_a_data_packet() {
    let mut e = Entities::new();
    e.add_player(2, "Angler", (3 * 32, 4 * 32, 3 * 32), 0, 0, 346, &None);
    assert!(e.add_object(10, 90, (6 * 32, 4 * 32, 6 * 32), 0, 0, (0, 0, 0), 2));
    assert_eq!(player(&e, 2).fish_hook, Some(10));
    e.data(2, &byte(0, 8));
    assert_eq!(player(&e, 2).fish_hook, Some(10), "still casting after the sprint flag");
}

/// VOX fisher: metadata index 21 (the bobber) reaches the client villager, and a rebuild for another entry keeps the tick the bobber last changed at (the
/// flight of the cast and the reel is timed by it).
#[test]
fn vox_fisher_the_hook_int_reaches_the_villager_and_its_tick_survives_other_data() {
    use mc_core::vox_ext::{fishing, types::Prof, view};
    let mut e = Entities::new();
    let meta = view::pack_meta(Prof::Fisherman, 1, false, false);
    let spawn = Some(vec![Some(SyncedEntry { type_: 2, id: view::META_INDEX as i32, value: Some(SyncedValue::Int(meta)), dirty: true })]);
    assert!(e.add_mob(7, 120, (8 * 32, 4 * 32, 8 * 32), 0, 0, 0, &spawn));
    let set_ticks = |e: &mut Entities, t: i32| {
        if let Entity::PathMob(m) = &mut e.map.get_mut(&7).expect("the villager").entity {
            m.base.ticks = t;
        }
    };
    let vox = |e: &Entities| match &e.map[&7].entity {
        Entity::PathMob(m) => (**m.vil.vox.as_ref().expect("a VOX villager")).clone(),
        _ => panic!("a mob"),
    };
    assert_eq!(vox(&e).hook, 0, "no bobber from a spawn without index 21");
    set_ticks(&mut e, 50);
    let h = fishing::pack(fishing::state::CAST, true, (3.0, -0.5, 0.0));
    e.data(7, &int(view::META_HOOK as i32, h));
    assert_eq!((vox(&e).hook, vox(&e).hook_tick), (h, 50));
    set_ticks(&mut e, 60);
    e.data(7, &byte(view::META_ACTIVITY as i32, 1));
    assert_eq!((vox(&e).hook, vox(&e).hook_tick), (h, 50), "another entry keeps the throw's tick");
    // a fisherman pushed aside re-sends the bite with a new offset: the dip is not restarted; a new state is
    set_ticks(&mut e, 70);
    let bite = fishing::pack(fishing::state::BITE, true, (3.0, -0.5, 0.0));
    e.data(7, &int(view::META_HOOK as i32, bite));
    assert_eq!(vox(&e).hook_tick, 70);
    set_ticks(&mut e, 75);
    let moved = fishing::pack(fishing::state::BITE, true, (2.5, -0.5, 0.25));
    e.data(7, &int(view::META_HOOK as i32, moved));
    assert_eq!((vox(&e).hook, vox(&e).hook_tick), (moved, 70), "an offset-only change keeps the dip's tick");
}
