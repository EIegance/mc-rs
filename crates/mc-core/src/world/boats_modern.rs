//! `bp_boats` on a world: the modern boat's tick (`AbstractBoat`: status, float, control, move) for the server and for the client that drives it,
//! the mobs that climb in, and the server's acceptance of a driver's `MCRS|Vehicle` move. The numbers are in `bp_ext/boats.rs`.

use super::*;
use crate::bp_ext::boats::{self, Input, Status};
use crate::entity::{Aabb, BoatEntity, Entity};
use crate::math_helper::floor_d;

fn ceil_i(v: f64) -> i32 {
    v.ceil() as i32
}

/// What a driver's client tells the server about the boat it moved (`MCRS|Vehicle`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DriveMove {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub yaw: f32,
    pub velocity: (f64, f64, f64),
    pub on_ground: bool,
}

impl World {
    /// `FluidState.getHeight(level, pos)`: water with water above it is a full block (else the boat's bottom, in the lower cell of a lake, would
    /// find the surface 1/9 under the cell's top and fall out of the water: audit item 1), otherwise the block's own height.
    fn boat_water_height(&mut self, x: i32, y: i32, z: i32, meta: i32) -> f64 {
        if self.get_material(x, y + 1, z) == Material::Water {
            1.0
        } else {
            boats::water_height(meta)
        }
    }

    /// `AbstractBoat.checkInWater` / `isUnderwater` / `getGroundFriction` together (`getStatus`): sets the surface and the friction under it.
    fn boat_modern_status(&mut self, b: &mut BoatEntity) -> Status {
        let s = b.base.shape;
        // isUnderwater: water over the top of the box
        let d = s.max_y + 0.001;
        let (x0, x1, z0, z1) = (floor_d(s.min_x), ceil_i(s.max_x), floor_d(s.min_z), ceil_i(s.max_z));
        let (y0, y1) = (floor_d(s.max_y), ceil_i(d));
        let mut under = false;
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if self.get_material(x, y, z) == Material::Water {
                        let meta = self.get_block_metadata(x, y, z);
                        if d < y as f64 + self.boat_water_height(x, y, z, meta) {
                            if meta != 0 {
                                b.bp_water_level = s.max_y;
                                return Status::UnderFlowingWater;
                            }
                            under = true;
                        }
                    }
                }
            }
        }
        if under {
            b.bp_water_level = s.max_y;
            return Status::UnderWater;
        }
        // checkInWater: water at the bottom of the box
        let (y0, y1) = (floor_d(s.min_y), ceil_i(s.min_y + 0.001));
        let mut level = f64::NEG_INFINITY;
        let mut in_water = false;
        for x in x0..x1 {
            for y in y0..y1 {
                for z in z0..z1 {
                    if self.get_material(x, y, z) == Material::Water {
                        let meta = self.get_block_metadata(x, y, z);
                        let top = y as f64 + self.boat_water_height(x, y, z, meta);
                        level = level.max(top);
                        in_water |= s.min_y < top;
                    }
                }
            }
        }
        b.bp_water_level = level;
        if in_water {
            return Status::InWater;
        }
        // getGroundFriction: something solid right under the box
        let slice = Aabb::new(s.min_x, s.min_y - 0.001, s.min_z, s.max_x, s.min_y, s.max_z);
        if self.get_block_collisions(&slice).is_empty() {
            Status::InAir
        } else {
            let under = self.get_block(floor_d((s.min_x + s.max_x) / 2.0), floor_d(s.min_y - 0.001), floor_d((s.min_z + s.max_z) / 2.0));
            b.bp_land_friction = boats::ground_friction(under);
            Status::OnLand
        }
    }

    /// One tick of the modern boat's own physics (client or server): where it floats, the friction and buoyancy, the keys of its driver (None: nobody
    /// steers), then the move. Returns what `Entity.move` met.
    pub(super) fn boat_modern_physics(&mut self, b: &mut BoatEntity, input: Option<Input>) -> (Vec<crate::entity::HazardOp>, bool) {
        b.bp_old_status = b.bp_status;
        b.bp_status = self.boat_modern_status(b);
        if b.bp_old_status == Status::InAir && b.bp_status == Status::InWater && b.base.velocity_y > -boats::SNAP_MAX_FALL {
            // `floatBoat`: a boat that comes down onto the water is set on its surface at once, not left to plunge and bob (it keeps no fall speed);
            // one that falls hard (3 blocks or more) still plunges in and splashes like 1.6.4's
            let dy = b.bp_water_level - boats::REST_DEPTH - b.base.shape.min_y;
            let (x, y, z) = (b.base.x, b.base.y, b.base.z);
            b.base.set_position(x, y + dy, z);
            b.base.velocity_y = 0.0;
        }
        let player = input.is_some();
        let (inv, vy) = boats::float(b.bp_status, b.bp_water_level, b.base.shape.min_y, b.base.height as f64, b.base.velocity_y, b.bp_land_friction, player);
        b.base.velocity_x *= inv as f64;
        b.base.velocity_z *= inv as f64;
        b.base.velocity_y = vy;
        b.bp_delta_rotation *= inv;
        b.bp_turned = 0.0;
        if let Some(i) = input {
            let (turn, push) = boats::control(&mut b.bp_delta_rotation, i);
            b.base.yaw += turn;
            b.bp_turned = turn;
            if b.base.yaw.abs() > 3600.0 {
                let shift = 3600.0f32.copysign(b.base.yaw);
                b.base.yaw -= shift;
                b.last_yaw -= shift;
            }
            let (px, pz) = boats::push_vector(b.base.yaw, push);
            b.base.velocity_x += px;
            b.base.velocity_z += pz;
        }
        b.pitch = 0.0;
        b.base.in_water = b.in_water;
        let (vx, vy, vz) = (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z);
        self.move_boat(b, vx, vy, vz)
    }

    /// `BoatEntity.tick()` of the server for `bp_boats`, after the base tick, the lead and the damage timers.
    pub(super) fn boat_modern_tick(&mut self, b: &mut BoatEntity) {
        b.bp_credit = (b.bp_credit + boats::MOVE_REFILL).min(boats::MOVE_CREDIT_CAP);
        if b.bp_drive > 0 {
            // the driver's client moves the boat (`MCRS|Vehicle`); the server only keeps up the rest of it. The block collisions of
            // `Entity.move` (tripwires, wooden plates, cactus, fire, portals) still run from where the client put it: no move, so no
            // fight with its prediction
            b.bp_drive -= 1;
            b.base.in_water = b.in_water;
            let in_water = b.base.in_water;
            let (ops, fizz) = self.move_tail(&mut b.base, in_water, 0);
            if self.boat_move_after(b, ops, fizz) {
                return;
            }
        } else {
            // a player at the helm steers by its input fields; a mob aboard does not
            let input = match self.rider_info(b.base.rider) {
                Some(r) if r.living && matches!(b.base.rider.and_then(|id| self.entity_map.get(&id)), Some(Entity::Player(_))) => Some(Input::from_ride(r.sideways_speed, r.forward_speed)),
                _ => None,
            };
            let (ops, fizz) = self.boat_modern_physics(b, input);
            if self.boat_move_after(b, ops, fizz) {
                return;
            }
        }
        self.boat_pushes_and_blocks(b);
        self.boat_modern_board(b);
    }

    /// Modern: a land mob that touches an empty boat climbs in (`AbstractBoat.tick`: `startRiding`). One rider only.
    fn boat_modern_board(&mut self, b: &mut BoatEntity) {
        if b.base.rider.is_some() || b.base.removed {
            return;
        }
        let area = b.base.shape.grown(0.2, -0.01, 0.2);
        for id in self.entities_in_box(Some(b.base.id), &area) {
            let ok = matches!(self.entity_map.get(&id), Some(Entity::PathMob(m))
                if boats::mob_can_board(m.kind) && m.base.vehicle.is_none() && m.base.rider.is_none() && !m.base.removed
                    && m.base.width < boats::MAX_PASSENGER_WIDTH && m.living.health > 0.0);
            if ok {
                if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
                    m.base.riding_pitch_delta = 0.0;
                    m.base.riding_yaw_delta = 0.0;
                    m.base.vehicle = Some(b.base.id);
                }
                b.base.rider = Some(id);
                return;
            }
        }
    }

    /// The server's own state of the boat `player` drives, with the boat's network id: what the driver's client is told when a move was refused
    /// (it takes it whatever the distance, else its boat stays where the server never put it).
    pub fn boat_drive_state(&self, player: u64) -> Option<(i32, DriveMove)> {
        let boat = self.entity_map.get(&player)?.base().vehicle?;
        let Some(Entity::Boat(b)) = self.entity_map.get(&boat) else { return None };
        if b.base.rider != Some(player) {
            return None;
        }
        let s = &b.base;
        Some((s.network_id, DriveMove { x: s.x, y: s.y, z: s.z, yaw: s.yaw, velocity: (s.velocity_x, s.velocity_y, s.velocity_z), on_ground: s.on_ground }))
    }

    /// `MCRS|Vehicle` from the driver `player`: moves its boat to where the client put it, if the player rides a boat, the server has the switch on
    /// and the move is within what a boat can do. True when taken.
    pub fn boat_accept_drive(&mut self, player: u64, m: DriveMove) -> bool {
        if !boats::on(self.backports) {
            return false;
        }
        let Some(boat) = self.entity_map.get(&player).and_then(|e| e.base().vehicle) else { return false };
        if !self.has_chunk((m.x.floor() as i32) >> 4, (m.z.floor() as i32) >> 4) {
            return false;
        }
        let Some(Entity::Boat(b)) = self.entity_map.get_mut(&boat) else { return false };
        if b.base.rider != Some(player) || b.bp_credit == 0 || !boats::move_is_sane((b.base.x, b.base.y, b.base.z), (m.x, m.y, m.z)) {
            return false;
        }
        if !(m.yaw.is_finite() && [m.velocity.0, m.velocity.1, m.velocity.2].iter().all(|v| v.is_finite() && v.abs() <= boats::MAX_VELOCITY)) {
            return false;
        }
        b.bp_credit -= 1;
        b.bp_drive = boats::DRIVE_GRACE;
        b.base.set_position(m.x, m.y, m.z);
        b.base.yaw = m.yaw;
        (b.base.velocity_x, b.base.velocity_y, b.base.velocity_z) = m.velocity;
        b.base.on_ground = m.on_ground;
        true
    }
}
