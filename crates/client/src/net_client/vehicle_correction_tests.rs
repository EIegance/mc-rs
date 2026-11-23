//! DESYNC-1: the server's `MCRS|Vehicle` correction of the boat the local player drives.

use super::entities::Entities;
use mc_core::entity::Entity;
use mc_net::vehicle_channel::{VehicleMove, FLAG_ON_GROUND};

fn driven_boat() -> Entities {
    let mut e = Entities::new();
    assert!(e.add_object(5, 1, (8 * 32, 64 * 32, 8 * 32), 0, 0, (0, 0, 0), 0));
    e.attach(99, 5, 99);
    e.own_id = Some(99);
    if let Some(Entity::Boat(b)) = e.map.get_mut(&5).map(|r| &mut r.entity) {
        b.bp_modern = true;
    }
    e
}

#[test]
fn a_correction_moves_the_driven_boat_at_any_distance() {
    let mut e = driven_boat();
    let m = VehicleMove { id: 5, x: 100.5, y: 63.0, z: -20.25, yaw: 33.0, velocity: (0.1, 0.0, 0.2), flags: FLAG_ON_GROUND, seq: 1 };
    assert!(e.vehicle_correction(&m));
    let Entity::Boat(b) = &e.map[&5].entity else { panic!("a boat") };
    assert_eq!((b.base.x, b.base.y, b.base.z, b.base.yaw), (100.5, 63.0, -20.25, 33.0));
    assert_eq!((b.base.velocity_x, b.base.velocity_z), (0.1, 0.2));
    assert!(b.base.on_ground && b.lerp_steps == 0);
}

#[test]
fn a_correction_for_another_boat_or_a_bad_number_is_ignored() {
    let mut e = driven_boat();
    let m = VehicleMove { id: 6, x: 1.0, y: 1.0, z: 1.0, yaw: 0.0, velocity: (0.0, 0.0, 0.0), flags: 0, seq: 1 };
    assert!(!e.vehicle_correction(&m));
    assert!(!e.vehicle_correction(&VehicleMove { id: 5, x: f64::NAN, ..m }));
    // a boat nobody local drives eases to the position packets instead
    let mut other = Entities::new();
    assert!(other.add_object(5, 1, (0, 64 * 32, 0), 0, 0, (0, 0, 0), 0));
    assert!(!other.vehicle_correction(&VehicleMove { id: 5, ..m }));
}

/// DS1: a stall refuses a run of moves and the server answers each; once the first answer has snapped the boat, the answers to the moves sent
/// before that snap are stale (the boat is right again and has sailed on) and must not snap it back. An answer to a later move is taken.
#[test]
fn a_correction_older_than_the_last_snap_is_ignored() {
    let mut e = driven_boat();
    e.vehicle_seq = 20; // twenty moves sent so far
    let at = |x: f64, seq: u32| VehicleMove { id: 5, x, y: 64.0, z: 8.0, yaw: 0.0, velocity: (0.0, 0.0, 0.0), flags: 0, seq };
    assert!(e.vehicle_correction(&at(10.0, 16)), "the first answer snaps");
    let x_of = |e: &Entities| match &e.map[&5].entity {
        Entity::Boat(b) => b.base.x,
        _ => panic!("a boat"),
    };
    assert_eq!(x_of(&e), 10.0);
    // the boat sails on, the answers of moves 17..20 (sent before the snap) arrive
    if let Some(Entity::Boat(b)) = e.map.get_mut(&5).map(|r| &mut r.entity) {
        b.base.set_position(10.8, 64.0, 8.0);
    }
    for seq in 17..=20 {
        assert!(!e.vehicle_correction(&at(10.0, seq)), "stale answer {seq}");
    }
    assert_eq!(x_of(&e), 10.8);
    // a move sent after the snap that is refused is answered and taken
    e.vehicle_seq = 25;
    assert!(e.vehicle_correction(&at(11.0, 23)));
    assert_eq!(x_of(&e), 11.0);
}
