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
    let m = VehicleMove { id: 5, x: 100.5, y: 63.0, z: -20.25, yaw: 33.0, velocity: (0.1, 0.0, 0.2), flags: FLAG_ON_GROUND };
    assert!(e.vehicle_correction(&m));
    let Entity::Boat(b) = &e.map[&5].entity else { panic!("a boat") };
    assert_eq!((b.base.x, b.base.y, b.base.z, b.base.yaw), (100.5, 63.0, -20.25, 33.0));
    assert_eq!((b.base.velocity_x, b.base.velocity_z), (0.1, 0.2));
    assert!(b.base.on_ground && b.lerp_steps == 0);
}

#[test]
fn a_correction_for_another_boat_or_a_bad_number_is_ignored() {
    let mut e = driven_boat();
    let m = VehicleMove { id: 6, x: 1.0, y: 1.0, z: 1.0, yaw: 0.0, velocity: (0.0, 0.0, 0.0), flags: 0 };
    assert!(!e.vehicle_correction(&m));
    assert!(!e.vehicle_correction(&VehicleMove { id: 5, x: f64::NAN, ..m }));
    // a boat nobody local drives eases to the position packets instead
    let mut other = Entities::new();
    assert!(other.add_object(5, 1, (0, 64 * 32, 0), 0, 0, (0, 0, 0), 0));
    assert!(!other.vehicle_correction(&VehicleMove { id: 5, ..m }));
}
