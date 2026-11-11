//! The backports of BP-9 on a world: modern boats (`bp_boats`) - speed and acceleration, no break on a bump, floating, the 1.6.4 seat, one rider that may
//! be an animal, no ice gliding, and the server's check of a driver's move. With the set empty (a world's default) the boat is 1.6.4's.

use super::*;
use crate::chunk::Chunk;
use crate::entity::{BoatEntity, Entity, MobKind, PlayerEntity};
use mc_backports::{Backports, Feature};

const WATER: u8 = 9;

fn modern() -> Backports {
    Backports::none().with(Feature::Boats, true)
}

/// A lake (water up to y = 63) over 7 x 7 chunks, the backports `b`, a survival player not yet in the world.
fn lake(b: Backports) -> (World, PlayerEntity) {
    let mut w = World::new(true);
    let mut blocks = vec![0u8; 16 * 16 * 256];
    for bx in 0..16 {
        for bz in 0..16 {
            for y in 0..64 {
                blocks[bx << 11 | bz << 7 | y] = if y < 50 { 1 } else { WATER };
            }
        }
    }
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(Chunk::from_blocks(&blocks, cx, cz, true));
        }
    }
    w.backports = b;
    w.spawn_animals = true;
    w.do_mob_spawning = false;
    w.spawn_point = (8, 63, 8);
    let mut p = w.new_server_player("t", (8, 64, 8), 0, 0);
    World::set_position_and_angles(&mut p.base, &mut p.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    p.base.on_ground = true;
    p.spawn_protection_ticks = 0;
    (w, p)
}

fn boat_at(w: &mut World, x: f64, y: f64, z: f64) -> u64 {
    let b = BoatEntity::new(x, y, z, w.entity_randoms);
    w.add_entity_id(Entity::Boat(b)).expect("a boat")
}

fn boat(w: &World, id: u64) -> &BoatEntity {
    match &w.entity_map[&id] {
        Entity::Boat(b) => b,
        _ => panic!("a boat"),
    }
}

fn boat_mut(w: &mut World, id: u64) -> &mut BoatEntity {
    match w.entity_map.get_mut(&id) {
        Some(Entity::Boat(b)) => b,
        _ => panic!("a boat"),
    }
}

fn tick(w: &mut World, id: u64, n: usize) {
    for _ in 0..n {
        w.tick_entity_with_player_tick(id, &mut |_, _| {});
    }
}

/// A player aboard the boat with keys held (the input fields the server keeps): `sideways` > 0 is A, `forward` > 0 is W.
fn drive(w: &mut World, p: PlayerEntity, boat_id: u64, sideways: f32, forward: f32) -> u64 {
    let pid = w.add_player_entity(Entity::Player(Box::new(p)));
    if let Some(Entity::Player(pp)) = w.entity_map.get_mut(&pid) {
        pp.base.vehicle = Some(boat_id);
        pp.living.sideways_speed = sideways;
        pp.living.forward_speed = forward;
    }
    boat_mut(w, boat_id).base.rider = Some(pid);
    pid
}

fn speed(w: &World, id: u64) -> f64 {
    let b = &boat(w, id).base;
    (b.velocity_x * b.velocity_x + b.velocity_z * b.velocity_z).sqrt()
}

fn planks_and_sticks(w: &World) -> usize {
    w.entity_map.values().filter(|e| matches!(e, Entity::Item(i) if i.stack.id == 5 || i.stack.id == 280)).count()
}

fn wall(w: &mut World, x: i32) {
    for y in 55..75 {
        for z in -8..24 {
            w.set_block_with_metadata(x, y, z, 1, 0, 3);
        }
    }
}

#[test]
fn a_driven_boat_accelerates_to_modern_top_speed() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    drive(&mut w, p, b, 0.0, 0.98);
    tick(&mut w, b, 10);
    let early = speed(&w, b);
    assert!(early > 0.1 && early < 0.3, "building up: {early}");
    tick(&mut w, b, 60);
    let top = speed(&w, b);
    assert!(top > 0.36 && top <= 0.4 + 1e-9, "faster than 1.6.4's 0.35 cap, settling at 0.4: {top}");
    // it goes along its heading (yaw 0 is +x), and nothing was thrown out
    assert!(boat(&w, b).base.x > 30.0 && (boat(&w, b).base.z - 8.5).abs() < 0.5);
    assert!(boat(&w, b).base.y < 64.2 && boat(&w, b).base.y > 63.5, "floats on the lake: {}", boat(&w, b).base.y);
}

#[test]
fn a_and_d_turn_the_boat() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let pid = drive(&mut w, p, b, 0.98, 0.0);
    tick(&mut w, b, 20);
    let left = boat(&w, b).base.yaw;
    assert!(left < -100.0, "A turns one way: {left}");
    if let Some(Entity::Player(pp)) = w.entity_map.get_mut(&pid) {
        pp.living.sideways_speed = -0.98;
    }
    boat_mut(&mut w, b).base.yaw = 0.0;
    boat_mut(&mut w, b).bp_delta_rotation = 0.0;
    tick(&mut w, b, 20);
    assert!(boat(&w, b).base.yaw > 100.0, "D turns the other: {}", boat(&w, b).base.yaw);
}

#[test]
fn a_hard_collision_does_not_break_a_modern_boat() {
    let (mut w, p) = lake(modern());
    wall(&mut w, 14);
    let b = boat_at(&mut w, 11.5, 64.0, 8.5);
    drive(&mut w, p, b, 0.0, 0.98);
    boat_mut(&mut w, b).base.velocity_x = 0.4;
    tick(&mut w, b, 30);
    let bo = boat(&w, b);
    assert!(!bo.base.removed, "still there");
    assert!(bo.base.x < 14.0, "stopped by the wall: {}", bo.base.x);
    assert_eq!(planks_and_sticks(&w), 0);
}

#[test]
fn the_same_bump_breaks_a_1_6_4_boat() {
    let (mut w, p) = lake(Backports::none());
    wall(&mut w, 14);
    let b = boat_at(&mut w, 11.5, 64.0, 8.5);
    drive(&mut w, p, b, 0.0, 0.98);
    boat_mut(&mut w, b).base.velocity_x = 0.3;
    tick(&mut w, b, 10);
    assert!(!w.entity_map.contains_key(&b) || boat(&w, b).base.removed, "broken");
    assert_eq!(planks_and_sticks(&w), 5, "planks and sticks");
}

#[test]
fn the_seat_is_where_1_6_4_put_it() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    for yaw in [0.0f32, 90.0, 37.0, -140.0] {
        boat_mut(&mut w, b).base.yaw = yaw;
        let be = w.entity_map[&b].clone();
        let (x, y, z) = w.vehicle_rider_position(&be, &p.base, true, false);
        let a = yaw as f64 * std::f64::consts::PI / 180.0;
        assert!((x - (8.5 + a.cos() * 0.4)).abs() < 1e-9 && (z - (8.5 + a.sin() * 0.4)).abs() < 1e-9, "yaw {yaw}");
        assert!((y - (be.base().y - 0.3 + (p.base.eye_height as f64 - 0.5))).abs() < 1e-6);
    }
}

#[test]
fn an_animal_pushed_into_a_boat_gets_in_and_only_one_does() {
    let (mut w, _p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let mob = |w: &mut World, x: f64| {
        let mut m = w.new_animal(MobKind::Pig, x, 64.0, 8.5);
        World::set_position_and_angles(&mut m.base, &mut m.living, x, 64.0, 8.5, 0.0, 0.0);
        w.add_loaded_entity(Entity::PathMob(m));
        w.next_entity_id
    };
    let pig = mob(&mut w, 8.5);
    let pig2 = mob(&mut w, 8.9);
    tick(&mut w, b, 2);
    let rider = boat(&w, b).base.rider.expect("a pig aboard");
    assert!(rider == pig || rider == pig2);
    let other = if rider == pig { pig2 } else { pig };
    assert_eq!(w.entity_map[&rider].base().vehicle, Some(b));
    assert_eq!(w.entity_map[&other].base().vehicle, None, "one rider");
}

#[test]
fn nothing_boards_a_boat_with_the_switch_off() {
    let (mut w, _p) = lake(Backports::none());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let mut m = w.new_animal(MobKind::Pig, 8.5, 64.0, 8.5);
    World::set_position_and_angles(&mut m.base, &mut m.living, 8.5, 64.0, 8.5, 0.0, 0.0);
    w.add_loaded_entity(Entity::PathMob(m));
    tick(&mut w, b, 3);
    assert_eq!(boat(&w, b).base.rider, None);
}

#[test]
fn ice_gives_no_extra_speed() {
    let run = |floor: i32| {
        let (mut w, p) = lake(modern());
        for x in 0..16 {
            for z in 0..16 {
                w.set_block_with_metadata(x, 63, z, floor, 0, 3);
            }
        }
        let b = boat_at(&mut w, 2.5, 64.0, 8.5);
        drive(&mut w, p, b, 0.0, 0.98);
        tick(&mut w, b, 25);
        boat(&w, b).base.x
    };
    let (stone, ice) = (run(1), run(79));
    assert!((stone - ice).abs() < 1e-9, "stone {stone}, ice {ice}");
    // and on land a boat is slow: the water would have taken it much further
    assert!(stone < 2.5 + 3.0, "{stone}");
}

#[test]
fn the_server_takes_a_drivers_move_within_limits_only() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let pid = drive(&mut w, p, b, 0.0, 0.0);
    let m = |x: f64| DriveMove { x, y: 63.6, z: 8.5, yaw: 12.0, velocity: (0.3, 0.0, 0.0), on_ground: false };
    assert!(w.boat_accept_drive(pid, m(8.9)));
    assert!((boat(&w, b).base.x - 8.9).abs() < 1e-9 && boat(&w, b).base.yaw == 12.0);
    // too far in one move, a teleport hack
    assert!(!w.boat_accept_drive(pid, m(30.0)));
    assert!((boat(&w, b).base.x - 8.9).abs() < 1e-9);
    // not a rider of any boat, or the switch off
    assert!(!w.boat_accept_drive(b, m(9.0)));
    w.backports = Backports::none();
    assert!(!w.boat_accept_drive(pid, m(9.2)));
}

#[test]
fn a_driven_boat_is_left_to_its_client_for_a_few_ticks() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let pid = drive(&mut w, p, b, 0.0, 0.98);
    assert!(w.boat_accept_drive(pid, DriveMove { x: 9.0, y: 63.6, z: 8.5, yaw: 0.0, velocity: (0.4, 0.0, 0.0), on_ground: false }));
    let x = boat(&w, b).base.x;
    tick(&mut w, b, 1);
    assert!((boat(&w, b).base.x - x).abs() < 1e-9, "the server did not move it again");
    // the client falls silent: the server steers it itself after the grace
    tick(&mut w, b, 6);
    assert!(boat(&w, b).base.x > x + 0.5);
}

#[test]
fn no_rider_no_crash_on_an_empty_modern_boat_and_it_drifts_to_a_stop() {
    let (mut w, _p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    boat_mut(&mut w, b).base.velocity_x = 0.4;
    tick(&mut w, b, 60);
    assert!(speed(&w, b) < 0.01);
    assert!(!boat(&w, b).base.removed);
}

/// The surface of the test lake (water up to y = 63: a source block's surface is 8/9 up).
const SURFACE: f64 = 63.0 + 8.0 / 9.0;

#[test]
fn a_modern_boat_floats_as_high_as_a_1_6_4_boat() {
    // the bottom of the hull in still water, after the bobbing has died away
    let rest = |b: Backports| {
        let (mut w, _p) = lake(b);
        let id = boat_at(&mut w, 8.5, 64.0, 8.5);
        tick(&mut w, id, 200);
        // (1.6.4's boat bobs a little: the mean of 100 ticks)
        let mut sum = 0.0;
        for _ in 0..100 {
            tick(&mut w, id, 1);
            sum += boat(&w, id).base.shape.min_y;
        }
        sum / 100.0
    };
    let modern_depth = SURFACE - rest(modern());
    let vanilla_depth = SURFACE - rest(Backports::none());
    assert!((modern_depth - crate::bp_ext::boats::REST_DEPTH).abs() < 0.05, "modern: the hull is {modern_depth} under the surface");
    assert!((modern_depth - vanilla_depth).abs() < 0.1, "1.6.4 floats {vanilla_depth} deep, modern {modern_depth}");
    // the rim is well above the water (hull 0.6 high)
    assert!(0.6 - modern_depth > 0.4);
}

#[test]
fn a_modern_boat_splashes_where_a_1_6_4_boat_does_and_is_otherwise_silent() {
    let splashes = |b: Backports| {
        let (mut w, _p) = lake(b);
        w.log_sounds = true;
        let id = boat_at(&mut w, 8.5, 72.0, 8.5);
        tick(&mut w, id, 80);
        w.heard.iter().filter(|e| matches!(e, EntityEvent::Sound { name: "liquid.splash", .. })).count()
    };
    let vanilla = splashes(Backports::none());
    let modern_splashes = splashes(modern());
    assert!(modern_splashes >= vanilla.min(1) && modern_splashes <= vanilla.max(1) * 3, "1.6.4 splashes {vanilla} times, modern {modern_splashes}");
    // and nothing else sounds while it floats and sails: no step, no paddle sound
    let (mut w, p) = lake(modern());
    w.log_sounds = true;
    let id = boat_at(&mut w, 8.5, 64.0, 8.5);
    tick(&mut w, id, 40);
    w.heard.clear();
    drive(&mut w, p, id, 0.0, 0.98);
    tick(&mut w, id, 60);
    assert!(w.heard.iter().all(|e| !matches!(e, EntityEvent::Sound { .. })), "1.6.4 plays nothing while a boat is sailed: {:?}", w.heard);
}

/// DESYNC-1: a client that hitched runs its ticks in one burst (5 to 10 `MCRS|Vehicle` moves reach the server in one tick). None may be dropped:
/// the old cap of three left the server's boat 0.8 behind, so the next move was "too far" and every one after it, for good.
#[test]
fn a_burst_of_driver_moves_in_one_tick_keeps_the_boats_together() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let pid = drive(&mut w, p, b, 0.0, 0.0);
    let m = |x: f64| DriveMove { x, y: 63.6, z: 8.5, yaw: 0.0, velocity: (0.4, 0.0, 0.0), on_ground: false };
    let mut x = 8.5;
    for _ in 0..3 {
        // six moves at top speed in one tick, then a normal one a tick for a while
        for _ in 0..6 {
            x += 0.4;
            assert!(w.boat_accept_drive(pid, m(x)), "a lag burst is taken at x {x}");
        }
        tick(&mut w, b, 1);
        for _ in 0..4 {
            x += 0.4;
            assert!(w.boat_accept_drive(pid, m(x)));
            tick(&mut w, b, 1);
        }
    }
    assert!((boat(&w, b).base.x - x).abs() < 0.1, "server {} client {x}", boat(&w, b).base.x);
}

/// DESYNC-1: a move that is refused (here more than the bucket) leaves the server's boat where it is, and `boat_drive_state` is what the server
/// tells the driver; a player who drives nothing has none.
#[test]
fn a_refused_move_names_the_servers_boat() {
    let (mut w, p) = lake(modern());
    let b = boat_at(&mut w, 8.5, 64.0, 8.5);
    let pid = drive(&mut w, p, b, 0.0, 0.0);
    let m = |x: f64| DriveMove { x, y: 63.6, z: 8.5, yaw: 5.0, velocity: (0.4, 0.0, 0.0), on_ground: false };
    assert!(w.boat_accept_drive(pid, m(8.9)));
    assert!(!w.boat_accept_drive(pid, m(40.0)));
    let (id, s) = w.boat_drive_state(pid).expect("the boat it drives");
    assert_eq!(id, boat(&w, b).base.network_id);
    assert!((s.x - 8.9).abs() < 1e-9 && s.yaw == 5.0 && s.velocity.0 == 0.4);
    // a flood past the bucket is refused too, and the bucket refills with the ticks
    let mut taken = 0;
    for i in 0..40 {
        taken += w.boat_accept_drive(pid, m(8.9 + 0.001 * i as f64)) as u32;
    }
    assert!(taken <= crate::bp_ext::boats::MOVE_CREDIT_CAP as u32, "{taken}");
    tick(&mut w, b, 1);
    assert!(w.boat_accept_drive(pid, m(9.0)));
    assert!(w.boat_drive_state(b).is_none(), "the boat itself drives nothing");
}
