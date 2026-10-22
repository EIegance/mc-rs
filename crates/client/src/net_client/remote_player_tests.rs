//! Q25: another player's body as the client animates it between the server's packets. `RemoteClientPlayerEntity.mobTick` eases the
//! position over 3 steps towards the last packet; `LivingEntity.tick` then turns the body (`bodyMovement`) towards the direction the
//! last tick moved in, within 75 degrees of the head. The expected numbers come from a model of exactly those formulas with Java's `float`
//! rounding after every operation (the packets of a walking player: +6/32 block in x at server ticks 0, 2 and 4).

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

fn player(e: &Entities, id: i32) -> &mc_core::entity::PlayerEntity {
    match &e.map[&id].entity {
        Entity::Player(p) => p,
        _ => panic!("a player"),
    }
}

/// (x, body yaw) after each of the 14 ticks of the model.
const WALK: [(f64, f32); 14] = [
    (8.0625, -27.000002),
    (8.125, -45.9),
    (8.208333333333334, -47.304),
    (8.291666666666668, -48.09024),
    (8.381944444444445, -48.530537),
    (8.472222222222221, -48.7771),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
    (8.5625, -48.915176),
];

fn walk(e: &mut Entities, w: &mut World, tick: usize) {
    if matches!(tick, 0 | 2 | 4) {
        e.moved(w, 9, (6, 0, 0), None);
    }
    e.tick(w);
}

#[test]
fn a_walking_player_eases_over_three_steps_and_its_body_turns_towards_the_way_it_moves() {
    let mut w = world();
    let mut e = Entities::new();
    e.add_player(9, "Walker", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
    for (tick, (x, body)) in WALK.iter().enumerate() {
        walk(&mut e, &mut w, tick);
        let p = player(&e, 9);
        assert!((p.base.x - x).abs() < 1e-9, "tick {tick}: x {} not {x}", p.base.x);
        assert!((p.living.body_yaw - body).abs() < 1e-3, "tick {tick}: body {} not {body}", p.living.body_yaw);
        // the head (yaw 0) is never more than 75 degrees from the body
        assert!(p.living.body_yaw.abs() <= 75.0 + 1e-3);
    }
}

#[test]
fn the_body_of_a_player_that_stands_still_keeps_its_yaw_and_the_last_value_is_the_one_before() {
    let mut w = world();
    let mut e = Entities::new();
    e.add_player(9, "Walker", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
    for tick in 0..14 {
        let before = player(&e, 9).living.body_yaw;
        walk(&mut e, &mut w, tick);
        let l = &player(&e, 9).living;
        assert_eq!(l.last_body_yaw, before, "tick {tick}: last_body_yaw is the body of the tick before");
    }
}

#[test]
fn a_data_packet_in_mid_walk_does_not_disturb_the_body_or_the_limbs() {
    // (the sneak flag, `Entity.setSneaking`: the client rebuilds the player from its data; what only the client's tick knows stays)
    let flags = Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(2)), dirty: true })]);
    let run = |with_packet: bool| {
        let mut w = world();
        let mut e = Entities::new();
        e.add_player(9, "Walker", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
        let mut seen = Vec::new();
        for tick in 0..14 {
            if with_packet && tick == 3 {
                e.data(9, &flags);
            }
            walk(&mut e, &mut w, tick);
            let p = player(&e, 9);
            let l = &p.living;
            seen.push([
                p.base.x,
                p.base.y,
                p.base.z,
                l.body_yaw as f64,
                l.last_body_yaw as f64,
                l.head_yaw as f64,
                l.last_head_yaw as f64,
                l.last_x,
                l.last_z,
                l.walk_animation_speed as f64,
                l.last_walk_animation_speed as f64,
                l.walk_animation_progress as f64,
            ]);
        }
        (seen, player(&e, 9).base.sneaking)
    };
    let (plain, _) = run(false);
    let (with_data, sneaking) = run(true);
    assert!(sneaking, "the flag reached the player");
    assert_eq!(plain, with_data, "the rebuild changed what the renderer interpolates");
}

/// (yaw, body yaw) after each tick of a player at rest that is turned to 120 * 360 / 256 degrees by one packet: the yaw eases over 3 ticks
/// and the body is held within 75 degrees of it (and pushed a fifth of the turn beyond 50 degrees: `turn * turn > 2500`).
const TURN: [(f32, f32); 4] = [(56.25, 11.25), (112.5, 52.5), (168.75, 108.75), (168.75, 120.75)];

#[test]
fn the_body_of_a_player_that_turns_its_head_is_held_within_75_degrees_either_way() {
    for sign in [1.0f32, -1.0] {
        let mut w = world();
        let mut e = Entities::new();
        e.add_player(9, "Turner", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
        e.moved(&mut w, 9, (0, 0, 0), Some(((sign * 120.0) as i8, 0)));
        for (tick, (yaw, body)) in TURN.iter().enumerate() {
            e.tick(&mut w);
            let p = player(&e, 9);
            assert!((p.base.yaw - sign * yaw).abs() < 1e-3, "sign {sign} tick {tick}: yaw {} not {}", p.base.yaw, sign * yaw);
            assert!((p.living.body_yaw - sign * body).abs() < 1e-3, "sign {sign} tick {tick}: body {} not {}", p.living.body_yaw, sign * body);
        }
    }
}

#[test]
fn a_player_that_moves_less_than_five_hundredths_of_a_block_a_tick_does_not_turn_its_body() {
    // +4/32 over three ticks: 0.0417 a tick, `0.0417^2 = 0.00174 < 0.0025000002`
    let mut w = world();
    let mut e = Entities::new();
    e.add_player(9, "Creeper", (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None);
    e.moved(&mut w, 9, (4, 0, 0), None);
    for tick in 0..3 {
        e.tick(&mut w);
        let p = player(&e, 9);
        assert!(p.base.x > 8.0, "tick {tick}: it moved");
        assert_eq!(p.living.body_yaw, 0.0, "tick {tick}: too slow to turn the body");
    }
}

/// Packet-coverage audit: `handleAddMob` gives the mob the packet's velocity (`velocityX / 8000.0F`: a mob that comes into range in the
/// middle of a jump or a fall); a data packet afterwards keeps it.
#[test]
fn a_mob_spawns_with_the_velocity_of_its_packet() {
    let mut e = Entities::new();
    const SQUID: i32 = 94;
    assert!(e.add_mob(5, SQUID, (8 * 32, 64 * 32, 8 * 32), 0, 0, 0, &None));
    e.spawn_velocity(5, (8000, -4000, 1));
    let v = |e: &Entities| match &e.map[&5].entity {
        Entity::PathMob(m) => (m.base.velocity_x, m.base.velocity_y, m.base.velocity_z),
        _ => panic!("a mob"),
    };
    assert_eq!(v(&e), (1.0, -0.5, (1.0f32 / 8000.0f32) as f64));
    e.data(5, &Some(vec![Some(SyncedEntry { type_: 0, id: 0, value: Some(SyncedValue::Byte(0)), dirty: true })]));
    assert_eq!(v(&e), (1.0, -0.5, (1.0f32 / 8000.0f32) as f64), "a rebuild keeps the velocity");
}

/// Packet-coverage audit: `handleAddPlayer` / `handleAddMob` read the angle bytes as `packet.yaw * 360 / 256.0F` (an int product, a float
/// division): 100 is 140.625 degrees, not the 140 of an integer division. The mob's head and pitch the same.
#[test]
fn the_angle_bytes_of_a_spawn_packet_keep_their_fraction_of_a_degree() {
    let mut e = Entities::new();
    e.add_player(9, "Turner", (8 * 32, 64 * 32, 8 * 32), 100, -5, 0, &None);
    let p = player(&e, 9);
    assert_eq!(p.base.yaw, 140.625f32);
    assert_eq!(p.living.pitch, -7.03125f32);
    const COW: i32 = 92;
    assert!(e.add_mob(5, COW, (8 * 32, 64 * 32, 8 * 32), 100, -5, 3, &None));
    let Entity::PathMob(m) = &e.map[&5].entity else { panic!("a mob") };
    assert_eq!(m.base.yaw, 140.625f32);
    assert_eq!(m.living.pitch, -7.03125f32);
    assert_eq!(m.living.head_yaw, 4.21875f32);
}
