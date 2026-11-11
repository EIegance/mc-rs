//! Minecarts, boats and riding (D160): `MinecartEntity` (rail physics, collisions between carts, damage and drops),
//! `BoatEntity`, `Entity.startRiding` / `rideTick` / `updateRiderPositon` and the entities' share of
//! `World.tickEntities` (a rider is ticked by its vehicle), bug-for-bug.

use super::*;
use crate::entity::{Aabb, BoatEntity, Entity, EntityBase, MinecartEntity, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::{floor_d, wrap_degrees_d, wrap_degrees_f};

/// `MinecartEntity.ADJACENT_RAIL_POSITIONS_BY_SHAPE`.
const ADJACENT: [[[i32; 3]; 2]; 10] = [
    [[0, 0, -1], [0, 0, 1]],
    [[-1, 0, 0], [1, 0, 0]],
    [[-1, -1, 0], [1, 0, 0]],
    [[-1, 0, 0], [1, -1, 0]],
    [[0, 0, -1], [0, -1, 1]],
    [[0, -1, -1], [0, 0, 1]],
    [[0, 0, 1], [1, 0, 0]],
    [[0, 0, 1], [-1, 0, 0]],
    [[0, 0, -1], [-1, 0, 0]],
    [[0, 0, -1], [1, 0, 0]],
];

const MINECART_ITEM: i32 = 328;

/// What a vehicle's tick reads of its rider.
#[derive(Clone, Copy, Debug)]
pub(super) struct RiderInfo {
    pub living: bool,
    pub forward_speed: f32,
    pub sideways_speed: f32,
    pub yaw: f32,
}

/// What a minecart's `takeDamage(source, ..)` needs of the `DamageSource`: `isFire()` and `isExplosive()` (the drops of a
/// furnace or TNT cart, and whether a TNT cart goes off).
#[derive(Clone, Copy, Debug, Default)]
pub struct CartHit {
    pub fire: bool,
    pub explosive: bool,
}

/// `AbstractRailBlock.isRail(block)`.
pub fn is_rail(id: i32) -> bool {
    id == 66 || id == 27 || id == 28 || id == 157
}

impl World {
    // ---- creation

    /// `MinecartEntity.create(world, x, y, z, variant)` (the entity's Random takes the next seed; `add_entity` assigns the
    /// network id).
    pub fn new_minecart(&self, variant: i32, x: f64, y: f64, z: f64) -> Entity {
        Entity::Minecart(MinecartEntity::new(variant, x, y, z, self.entity_randoms))
    }

    /// `new BoatEntity(world, x, y, z)`.
    pub fn new_boat(&self, x: f64, y: f64, z: f64) -> Entity {
        Entity::Boat(BoatEntity::new(x, y, z, self.entity_randoms))
    }

    /// The constructor of an entity that is never added still took a network id and an entity Random seed.
    pub fn entity_constructed_unused(&mut self) {
        self.next_network_id += 1;
        self.entity_randoms += 1;
    }

    // ---- riders

    pub(super) fn rider_info(&self, id: Option<u64>) -> Option<RiderInfo> {
        let e = self.entity_map.get(&id?)?;
        Some(match e {
            Entity::Player(p) => RiderInfo { living: true, forward_speed: p.living.forward_speed, sideways_speed: p.living.sideways_speed, yaw: p.base.yaw },
            Entity::PathMob(m) => RiderInfo { living: true, forward_speed: m.living.forward_speed, sideways_speed: m.living.sideways_speed, yaw: m.base.yaw },
            Entity::Bat(m) => RiderInfo { living: true, forward_speed: m.living.forward_speed, sideways_speed: m.living.sideways_speed, yaw: m.base.yaw },
            other => RiderInfo { living: false, forward_speed: 0.0, sideways_speed: 0.0, yaw: other.base().yaw },
        })
    }

    /// `rider.getRideHeight()`: the eye height field (a player's less 0.5F).
    fn ride_height(rider: &EntityBase, player: bool, skeleton: bool) -> f64 {
        if player {
            (rider.eye_height - 0.5f32) as f64
        } else if skeleton {
            rider.eye_height as f64 - 0.5
        } else {
            rider.eye_height as f64
        }
    }

    /// `vehicle.updateRiderPositon()`: where the rider is put (None: nothing rides it).
    pub fn vehicle_rider_position(&self, vehicle: &Entity, rider: &EntityBase, player: bool, skeleton: bool) -> (f64, f64, f64) {
        let ride = Self::ride_height(rider, player, skeleton);
        match vehicle {
            Entity::Minecart(m) => {
                // getMountHeight: height * 0.0 - 0.3F
                let mount = m.base.height as f64 * 0.0 - 0.3f32 as f64;
                (m.base.x, m.base.y + mount + ride, m.base.z)
            }
            Entity::Boat(b) => {
                let a = b.base.yaw as f64 * std::f64::consts::PI / 180.0;
                let dx = mc_jvm::java_math::cos(a) * 0.4;
                let dz = mc_jvm::java_math::sin(a) * 0.4;
                let mount = b.base.height as f64 * 0.0 - 0.3f32 as f64;
                (b.base.x + dx, b.base.y + mount + ride, b.base.z + dz)
            }
            Entity::PathMob(m) => {
                // Entity.getMountHeight: height * 0.75
                let mount = m.base.height as f64 * 0.75;
                match m.living.horse.as_ref().filter(|h| h.last_angry_anim > 0.0f32) {
                    // HorseBaseEntity.updateRiderPositon: a rearing horse lifts and sets its rider back
                    Some(h) => {
                        let var1 = crate::math_helper::sin(m.living.body_yaw * std::f32::consts::PI / 180.0f32);
                        let var2 = crate::math_helper::cos(m.living.body_yaw * std::f32::consts::PI / 180.0f32);
                        let var3 = 0.7f32 * h.last_angry_anim;
                        let var4 = 0.15f32 * h.last_angry_anim;
                        (m.base.x + (var3 * var1) as f64, m.base.y + mount + ride + var4 as f64, m.base.z - (var3 * var2) as f64)
                    }
                    None => (m.base.x, m.base.y + mount + ride, m.base.z),
                }
            }
            // (NP4: the vehicles of vanilla play are a minecart, a boat, a pig, a horse and a spider; only a crafted `Riding` compound
            // of a spawner or a chunk mounts anything on a bat, an item, an arrow ...)
            other => panic!("riding {:?} is not ported", std::mem::discriminant(other)),
        }
    }

    /// The body yaw a rearing horse gives its rider (`HorseBaseEntity.updateRiderPositon`).
    pub fn vehicle_rider_body_yaw(&self, vehicle: &Entity) -> Option<f32> {
        match vehicle {
            Entity::PathMob(m) if m.living.horse.as_ref().is_some_and(|h| h.last_angry_anim > 0.0f32) => Some(m.living.body_yaw),
            _ => None,
        }
    }

    /// `Entity.startRiding(entity)` of a player (`PlayerEntity` -> `Entity`), then `ServerPlayerEntity.startRiding`'s
    /// `AttachEntityPacket(0, this, this.vehicle)` and `networkHandler.teleport(x, y, z, yaw, pitch)`.
    pub fn player_start_riding(&mut self, p: &mut PlayerEntity, entity: Option<u64>) {
        if p.base.vehicle.is_some() && entity.is_none() {
            // PlayerEntity.startRiding: dismountRider(vehicle) (not on a client), the vehicle forgets its rider
            let v = p.base.vehicle.expect("a vehicle");
            self.player_dismount_rider(p, v);
            if let Some(v) = p.base.vehicle {
                if let Some(ve) = self.entity_map.get_mut(&v) {
                    ve.base_mut().rider = None;
                }
            }
            p.base.vehicle = None;
        } else {
            // Entity.startRiding
            p.base.riding_pitch_delta = 0.0;
            p.base.riding_yaw_delta = 0.0;
            match entity {
                None => {
                    // (a vehicle would have been handled above)
                    p.base.vehicle = None;
                }
                Some(v) => {
                    if let Some(old) = p.base.vehicle {
                        if let Some(oe) = self.entity_map.get_mut(&old) {
                            oe.base_mut().rider = None;
                        }
                    }
                    p.base.vehicle = Some(v);
                    if let Some(ve) = self.entity_map.get_mut(&v) {
                        ve.base_mut().rider = Some(p.base.id);
                    }
                }
            }
        }
        // ServerPlayerEntity.startRiding
        let vehicle_nid = p.base.vehicle.and_then(|v| self.entity_map.get(&v).map(|e| e.base().network_id).or(self.vehicle_nid_hint.filter(|h| h.0 == v).map(|h| h.1)));
        self.entity_notify(EntityEvent::Attach { player: p.base.id, vehicle: vehicle_nid });
        let (px, py, pz, yaw, pitch) = (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch);
        Self::update_position_and_angles(&mut p.base, &mut p.living, px, py, pz, yaw, pitch);
        self.sync_player_pos(p.base.id, (px, py, pz));
        self.entity_notify(EntityEvent::Teleport { player: p.base.id, x: px, y: py, z: pz, yaw: p.base.yaw, pitch: p.living.pitch });
    }

    /// `LivingEntity.dismountRider(entity)`: beside the vehicle where there is room and a floor, else on top of it.
    pub(super) fn player_dismount_rider(&mut self, p: &mut PlayerEntity, vehicle: u64) {
        // (a vehicle removed a moment ago - its rider is leaving the game - is still read)
        let (vx, vtop, vz) = match self.entity_map.get(&vehicle).or_else(|| self.removed_entities.get(&vehicle)) {
            Some(v) => {
                let b = v.base();
                (b.x, b.shape.min_y + b.height as f64, b.z)
            }
            None => panic!("dismounting from a vehicle that is not in the world is not ported"),
        };
        let (mut x3, mut y5, mut z7) = (vx, vtop, vz);
        let mut dx = -1.5f64;
        while dx < 2.0 {
            let mut dz = -1.5f64;
            while dz < 2.0 {
                if dx != 0.0 || dz != 0.0 {
                    let bx = (p.base.x + dx) as i32;
                    let bz = (p.base.z + dz) as i32;
                    let b = p.base.shape.moved(dx, 1.0, dz);
                    if self.get_block_collisions(&b).is_empty() {
                        // (`(int) posY`: a floor in a world with rows below 0, DEEP-AUDIT)
                        let by = self.path_trunc(p.base.y);
                        if self.has_solid_top(bx, by, bz) {
                            let (tx, ty, tz) = (p.base.x + dx, p.base.y + 1.0, p.base.z + dz);
                            self.player_teleport(p, tx, ty, tz);
                            return;
                        }
                        if self.has_solid_top(bx, by - 1, bz) || self.get_material(bx, by - 1, bz) == Material::Water {
                            x3 = p.base.x + dx;
                            y5 = p.base.y + 1.0;
                            z7 = p.base.z + dz;
                        }
                    }
                }
                dz += 1.5;
            }
            dx += 1.5;
        }
        self.player_teleport(p, x3, y5, z7);
    }

    /// `ServerPlayerEntity.teleport(x, y, z)`: `networkHandler.teleport(x, y, z, yaw, pitch)` - the player moved by
    /// `updatePositionAndAngles`, the packet to it (the network layer notes the target).
    pub(super) fn player_teleport(&mut self, p: &mut PlayerEntity, x: f64, y: f64, z: f64) {
        let (yaw, pitch) = (p.base.yaw, p.living.pitch);
        Self::update_position_and_angles(&mut p.base, &mut p.living, x, y, z, yaw, pitch);
        self.sync_player_pos(p.base.id, (x, y, z));
        self.entity_notify(EntityEvent::Teleport { player: p.base.id, x, y, z, yaw: p.base.yaw, pitch: p.living.pitch });
    }

    /// `Entity.rideTick()` of a mob that rides something (a skeleton on a spider), then `LivingEntity.rideTick` and
    /// `SkeletonEntity.rideTick`: the vehicle that is gone lets it go; else its velocity is cleared, it ticks, and the vehicle puts
    /// it back on itself and the angle differences are eased.
    pub(super) fn mob_ride_tick(&mut self, c: &mut crate::entity::PathMob) {
        let v = c.base.vehicle.expect("a vehicle");
        if self.entity_map.get(&v).is_none_or(|e| e.base().removed) {
            c.base.vehicle = None;
        } else {
            c.base.velocity_x = 0.0;
            c.base.velocity_y = 0.0;
            c.base.velocity_z = 0.0;
            self.animal_tick(c);
            if let Some(v) = c.base.vehicle {
                let skeleton = c.kind == crate::entity::MobKind::Skeleton;
                let (px, py, pz) = {
                    let ve = &self.entity_map[&v];
                    self.vehicle_rider_position(ve, &c.base, false, skeleton)
                };
                c.base.set_position(px, py, pz);
                let (vyaw, vlast_yaw, vpitch, vlast_pitch) = match &self.entity_map[&v] {
                    Entity::Minecart(m) => (m.base.yaw, m.last_yaw, m.pitch, m.last_pitch),
                    Entity::Boat(m) => (m.base.yaw, m.last_yaw, m.pitch, m.last_pitch),
                    Entity::PathMob(m) => (m.base.yaw, m.living.last_yaw, m.living.pitch, m.living.last_pitch),
                    // (NP4: see `vehicle_rider_position`)
                    _ => panic!("a mob riding that entity is not ported"),
                };
                let b = &mut c.base;
                b.riding_yaw_delta += (vyaw - vlast_yaw) as f64;
                b.riding_pitch_delta += (vpitch - vlast_pitch) as f64;
                while b.riding_yaw_delta >= 180.0 {
                    b.riding_yaw_delta -= 360.0;
                }
                while b.riding_yaw_delta < -180.0 {
                    b.riding_yaw_delta += 360.0;
                }
                while b.riding_pitch_delta >= 180.0 {
                    b.riding_pitch_delta -= 360.0;
                }
                while b.riding_pitch_delta < -180.0 {
                    b.riding_pitch_delta += 360.0;
                }
                let mut d1 = b.riding_yaw_delta * 0.5;
                let mut d3 = b.riding_pitch_delta * 0.5;
                let lim = 10.0f32 as f64;
                if d1 > lim {
                    d1 = lim;
                }
                if d1 < -lim {
                    d1 = -lim;
                }
                if d3 > lim {
                    d3 = lim;
                }
                if d3 < -lim {
                    d3 = -lim;
                }
                b.riding_yaw_delta -= d1;
                b.riding_pitch_delta -= d3;
            }
        }
        // LivingEntity.rideTick
        c.living.last_walk_progress = c.living.walk_progress;
        c.living.walk_progress = 0.0;
        c.base.fall_distance = 0.0;
        // SkeletonEntity.rideTick: the body turns with a mob it rides
        if c.kind == crate::entity::MobKind::Skeleton {
            if let Some(Entity::PathMob(m)) = c.base.vehicle.and_then(|v| self.entity_map.get(&v)) {
                c.living.body_yaw = m.living.body_yaw;
            }
        }
    }

    /// `PlayerEntity.rideTick()` (the player rides something): sneaking dismounts; else `LivingEntity.rideTick` over
    /// `Entity.rideTick` (the server's `tick()` is `tick`), then the riding statistics.
    pub fn player_ride_tick(&mut self, p: &mut PlayerEntity, tick: &mut dyn FnMut(&mut World, &mut PlayerEntity)) {
        if p.base.sneaking {
            self.player_start_riding(p, None);
            Self::player_set_sneaking(p, false);
            return;
        }
        let (x0, y0, z0, yaw0, pitch0) = (p.base.x, p.base.y, p.base.z, p.base.yaw, p.living.pitch);
        // Entity.rideTick
        let v = p.base.vehicle.expect("a vehicle");
        if self.entity_map.get(&v).is_none_or(|e| e.base().removed) {
            p.base.vehicle = None;
        } else {
            p.base.velocity_x = 0.0;
            p.base.velocity_y = 0.0;
            p.base.velocity_z = 0.0;
            tick(self, p);
            if let Some(v) = p.base.vehicle {
                let (px, py, pz) = {
                    let ve = &self.entity_map[&v];
                    self.vehicle_rider_position(ve, &p.base, true, false)
                };
                p.base.set_position(px, py, pz);
                if let Some(by) = self.vehicle_rider_body_yaw(&self.entity_map[&v]) {
                    p.living.body_yaw = by;
                }
                let (vyaw, vlast_yaw, vpitch, vlast_pitch) = {
                    match &self.entity_map[&v] {
                        Entity::Minecart(m) => (m.base.yaw, m.last_yaw, m.pitch, m.last_pitch),
                        Entity::Boat(m) => (m.base.yaw, m.last_yaw, m.pitch, m.last_pitch),
                        Entity::PathMob(m) => (m.base.yaw, m.living.last_yaw, m.living.pitch, m.living.last_pitch),
                        // (NP4: a player mounts a minecart (`RideableMinecartEntity.interact`), a boat, a pig or a horse only)
                        _ => panic!("riding that entity is not ported"),
                    }
                };
                p.base.riding_yaw_delta += (vyaw - vlast_yaw) as f64;
                p.base.riding_pitch_delta += (vpitch - vlast_pitch) as f64;
                while p.base.riding_yaw_delta >= 180.0 {
                    p.base.riding_yaw_delta -= 360.0;
                }
                while p.base.riding_yaw_delta < -180.0 {
                    p.base.riding_yaw_delta += 360.0;
                }
                while p.base.riding_pitch_delta >= 180.0 {
                    p.base.riding_pitch_delta -= 360.0;
                }
                while p.base.riding_pitch_delta < -180.0 {
                    p.base.riding_pitch_delta += 360.0;
                }
                let mut d1 = p.base.riding_yaw_delta * 0.5;
                let mut d3 = p.base.riding_pitch_delta * 0.5;
                let lim = 10.0f32 as f64;
                if d1 > lim {
                    d1 = lim;
                }
                if d1 < -lim {
                    d1 = -lim;
                }
                if d3 > lim {
                    d3 = lim;
                }
                if d3 < -lim {
                    d3 = -lim;
                }
                p.base.riding_yaw_delta -= d1;
                p.base.riding_pitch_delta -= d3;
            }
        }
        // LivingEntity.rideTick
        p.living.last_walk_progress = p.living.walk_progress;
        p.living.walk_progress = 0.0;
        p.base.fall_distance = 0.0;
        // PlayerEntity.rideTick
        p.last_bob = p.bob;
        p.bob = 0.0;
        self.player_riding_stats(p, p.base.x - x0, p.base.y - y0, p.base.z - z0);
        if let Some(v) = p.base.vehicle {
            if matches!(self.entity_map.get(&v), Some(Entity::PathMob(m)) if m.kind == crate::entity::MobKind::Pig) {
                p.living.pitch = pitch0;
                p.base.yaw = yaw0;
                // bodyYaw = the pig's
                if let Some(Entity::PathMob(m)) = self.entity_map.get(&v) {
                    p.living.body_yaw = m.living.body_yaw;
                }
            }
        }
    }

    /// `PlayerEntity.tickRidingRelatedStats` (the distance statistics are local: nothing is sent; the kilometre
    /// achievement "onARail" is not local).
    fn player_riding_stats(&mut self, p: &mut PlayerEntity, x: f64, y: f64, z: f64) {
        if p.base.vehicle.is_some() {
            let n = crate::math_helper::sqrt_d(x * x + y * y + z * z);
            let cm = (n * 100.0f32 + 0.5f32).floor() as i32;
            // 0 minecart, 1 boat, 2 pig
            let kind = match p.base.vehicle.and_then(|v| self.entity_map.get(&v)) {
                Some(Entity::Minecart(_)) => Some(0),
                Some(Entity::Boat(_)) => Some(1),
                Some(Entity::PathMob(m)) if m.kind == crate::entity::MobKind::Pig => Some(2),
                Some(Entity::PathMob(m)) if m.kind == crate::entity::MobKind::Horse && self.backports.is(mc_backports::Feature::MoreStats) => Some(3),
                _ => None,
            };
            if cm > 0 && kind == Some(3) {
                p.local_stat(crate::bp_ext::stats::CM_HORSE, cm);
            }
            if cm > 0 && kind == Some(1) {
                p.local_stat(crate::stats::CM_SAILED, cm);
            }
            if cm > 0 && kind == Some(2) {
                p.local_stat(crate::stats::CM_PIG, cm);
            }
            if cm > 0 && kind == Some(0) {
                p.local_stat(crate::stats::CM_MINECART, cm);
                let (fx, fy, fz) = (floor_d(p.base.x), floor_d(p.base.y), floor_d(p.base.z));
                match p.minecart_travel_start {
                    None => p.minecart_travel_start = Some((fx, fy, fz)),
                    Some((sx, sy, sz)) => {
                        // Vec3i.squaredDistanceTo(int, int, int) is float arithmetic
                        let (a, b, c) = ((sx - fx) as f32, (sy - fy) as f32, (sz - fz) as f32);
                        if a * a + b * b + c * c >= 1000000.0f32 {
                            // incrementStat(Achievements.TRAVEL_KILOMETER_BY_MINECART, 1): sent on every moving tick from then on
                            self.entity_notify(EntityEvent::Stat { player: p.base.id, stat: 5242880 + 11, amount: 1 });
                        }
                    }
                }
            }
        }
    }

    // ---- minecarts

    /// `AbstractRailBlock.isRail(world, x, y, z)`.
    fn rail_at(&mut self, x: i32, y: i32, z: i32) -> bool {
        is_rail(self.get_block(x, y, z))
    }

    /// `MinecartEntity.snapPositionToRail(x, y, z)`.
    fn snap_position_to_rail(&mut self, mut x: f64, mut y: f64, mut z: f64) -> Option<(f64, f64, f64)> {
        let x7 = floor_d(x);
        let mut y8 = floor_d(y);
        let z9 = floor_d(z);
        if self.rail_at(x7, y8 - 1, z9) {
            y8 -= 1;
        }
        let id = self.get_block(x7, y8, z9);
        if !is_rail(id) {
            return None;
        }
        let mut meta = self.get_block_metadata(x7, y8, z9);
        y = y8 as f64;
        if Self::rail_straight_only(id) {
            meta &= 7;
        }
        if (2..=5).contains(&meta) {
            y = (y8 + 1) as f64;
        }
        let a = ADJACENT[meta as usize];
        let var15 = x7 as f64 + 0.5 + a[0][0] as f64 * 0.5;
        let var17 = y8 as f64 + 0.5 + a[0][1] as f64 * 0.5;
        let var19 = z7_plus(z9, a[0][2]);
        let var21 = x7 as f64 + 0.5 + a[1][0] as f64 * 0.5;
        let var23 = y8 as f64 + 0.5 + a[1][1] as f64 * 0.5;
        let var25 = z7_plus(z9, a[1][2]);
        let var27 = var21 - var15;
        let var29 = (var23 - var17) * 2.0;
        let var31 = var25 - var19;
        let var13 = if var27 == 0.0 {
            z - z9 as f64
        } else if var31 == 0.0 {
            x - x7 as f64
        } else {
            let var33 = x - var15;
            let var35 = z - var19;
            (var33 * var27 + var35 * var31) * 2.0
        };
        x = var15 + var27 * var13;
        let mut var41 = var17 + var29 * var13;
        z = var19 + var31 * var13;
        if var29 < 0.0 {
            var41 += 1.0;
        }
        if var29 > 0.0 {
            var41 += 0.5;
        }
        let _ = y;
        // (`getVec3dPool().create(x, var41, z)`)
        self.vec3_pool.create_n(1);
        Some((x, var41, z))
    }

    /// `((AbstractRailBlock) block).isAlwaysStraight()`.
    fn rail_straight_only(id: i32) -> bool {
        id != 66
    }

    /// `MinecartEntity.moveOffRail(maxOffRailSpeed)`.
    fn minecart_move_off_rail(&mut self, m: &mut MinecartEntity, max: f64) {
        let b = &mut m.base;
        if b.velocity_x < -max {
            b.velocity_x = -max;
        }
        if b.velocity_x > max {
            b.velocity_x = max;
        }
        if b.velocity_z < -max {
            b.velocity_z = -max;
        }
        if b.velocity_z > max {
            b.velocity_z = max;
        }
        if b.on_ground {
            b.velocity_x *= 0.5;
            b.velocity_y *= 0.5;
            b.velocity_z *= 0.5;
        }
        let (vx, vy, vz) = (b.velocity_x, b.velocity_y, b.velocity_z);
        self.minecart_move(m, vx, vy, vz);
        let b = &mut m.base;
        if !b.on_ground {
            b.velocity_x *= 0.95f32 as f64;
            b.velocity_y *= 0.95f32 as f64;
            b.velocity_z *= 0.95f32 as f64;
        }
    }

    /// `Entity.move` of a minecart and what it met on the way (`takeDamage`: cactus and fire hurt it for 1).
    fn minecart_move(&mut self, m: &mut MinecartEntity, dx: f64, dy: f64, dz: f64) {
        // Entity.checkFallDamage -> takeFallDamage -> rider.takeFallDamage: a ridden cart landing with a fall is not ported
        let (ops, fizz) = self.move_entity_ex(&mut m.base, dx, dy, dz, false, true);
        self.minecart_move_after(m, ops, fizz);
    }

    /// What `Entity.move` meant for a minecart: the burning cart put out by rain (`random.fizz` from its own Random), the fall (a TNT cart
    /// goes off, the rider takes it), cactus and fire hurting it, the portals.
    pub(super) fn minecart_move_after(&mut self, m: &mut MinecartEntity, ops: Vec<crate::entity::HazardOp>, fizz: bool) {
        // Entity.checkFallDamage -> takeFallDamage: the rider takes the fall
        if m.base.landed_fall > 0.0 {
            // TntMinecartEntity.takeFallDamage: from 3 blocks, it goes off with the distance squared over 100
            if m.variant == 3 && m.base.landed_fall >= 3.0f32 {
                let v = m.base.landed_fall / 10.0f32;
                self.tnt_cart_explode(m, (v * v) as f64, None);
            }
            if let Some(r) = m.base.rider {
                self.rider_take_fall_damage(r, m.base.landed_fall);
            }
        }
        for op in ops {
            match op {
                crate::entity::HazardOp::Cactus => {
                    self.minecart_take_damage(m, 1.0, None);
                }
                // PortalBlock.onEntityCollision
                crate::entity::HazardOp::Portal => m.base.on_portal_block_collision(m.last_x, m.last_z),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1)
                    self.queue_end_portal_change(Entity::Minecart(m.clone()));
                    m.base.removed = true;
                    return;
                }
                crate::entity::HazardOp::Fire => {
                    self.minecart_take_damage_src(m, 1.0, None, CartHit { fire: true, explosive: false });
                }
                // (NP4, unreachable: see `boat_move_after`)
                other => panic!("a minecart meeting {other:?} is not ported"),
            }
        }
        // (`Entity.move` ends with the burning check: the damage of the blocks it touched came first)
        if fizz {
            // playSound("random.fizz", 0.7F, 1.6F + (r - r) * 0.4F) at its position less yOffset
            let pitch = 1.6f32 + (m.random.next_float() - m.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (m.base.x, m.base.y - m.base.eye_height as f64, m.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
    }

    /// `MinecartEntity.moveOnRail(x, y, z, maxSpeed, accel, rail, metadata)`.
    #[allow(clippy::too_many_arguments)]
    fn minecart_move_on_rail(&mut self, m: &mut MinecartEntity, x: i32, y: i32, z: i32, max_speed: f64, accel: f64, rail: i32, mut metadata: i32) {
        m.base.fall_distance = 0.0;
        let var10 = self.snap_position_to_rail(m.base.x, m.base.y, m.base.z);
        m.base.y = y as f64;
        let mut powered = false;
        let mut unpowered = false;
        if rail == 27 {
            powered = (metadata & 8) != 0;
            unpowered = !powered;
        }
        if Self::rail_straight_only(rail) {
            metadata &= 7;
        }
        if (2..=5).contains(&metadata) {
            m.base.y = (y + 1) as f64;
        }
        if metadata == 2 {
            m.base.velocity_x -= accel;
        }
        if metadata == 3 {
            m.base.velocity_x += accel;
        }
        if metadata == 4 {
            m.base.velocity_z += accel;
        }
        if metadata == 5 {
            m.base.velocity_z -= accel;
        }
        let a = ADJACENT[metadata as usize];
        let mut var14 = (a[1][0] - a[0][0]) as f64;
        let mut var16 = (a[1][2] - a[0][2]) as f64;
        let var18 = (var14 * var14 + var16 * var16).sqrt();
        let var20 = m.base.velocity_x * var14 + m.base.velocity_z * var16;
        if var20 < 0.0 {
            var14 = -var14;
            var16 = -var16;
        }
        let mut var22 = (m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z).sqrt();
        if var22 > 2.0 {
            var22 = 2.0;
        }
        m.base.velocity_x = var22 * var14 / var18;
        m.base.velocity_z = var22 * var16 / var18;
        if let Some(r) = self.rider_info(m.base.rider).filter(|r| r.living) {
            let var24 = r.forward_speed as f64;
            if var24 > 0.0 {
                let ang = r.yaw * std::f32::consts::PI / 180.0f32;
                let var26 = -mc_jvm::java_math::sin(ang as f64);
                let var28 = mc_jvm::java_math::cos(ang as f64);
                let var30 = m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z;
                if var30 < 0.01 {
                    m.base.velocity_x += var26 * 0.1;
                    m.base.velocity_z += var28 * 0.1;
                    unpowered = false;
                }
            }
        }
        if unpowered {
            let var49 = (m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z).sqrt();
            if var49 < 0.03 {
                m.base.velocity_x *= 0.0;
                m.base.velocity_y *= 0.0;
                m.base.velocity_z *= 0.0;
            } else {
                m.base.velocity_x *= 0.5;
                m.base.velocity_y *= 0.0;
                m.base.velocity_z *= 0.5;
            }
        }
        let var52 = x as f64 + 0.5 + a[0][0] as f64 * 0.5;
        let var53 = z as f64 + 0.5 + a[0][2] as f64 * 0.5;
        let var54 = x as f64 + 0.5 + a[1][0] as f64 * 0.5;
        let var32 = z as f64 + 0.5 + a[1][2] as f64 * 0.5;
        var14 = var54 - var52;
        var16 = var32 - var53;
        let var50 = if var14 == 0.0 {
            m.base.x = x as f64 + 0.5;
            m.base.z - z as f64
        } else if var16 == 0.0 {
            m.base.z = z as f64 + 0.5;
            m.base.x - x as f64
        } else {
            let var34 = m.base.x - var52;
            let var36 = m.base.z - var53;
            (var34 * var14 + var36 * var16) * 2.0
        };
        m.base.x = var52 + var14 * var50;
        m.base.z = var53 + var16 * var50;
        let (bx, by, bz) = (m.base.x, m.base.y + m.base.eye_height as f64, m.base.z);
        m.base.set_position(bx, by, bz);
        let mut var55 = m.base.velocity_x;
        let mut var56 = m.base.velocity_z;
        if m.base.rider.is_some() {
            var55 *= 0.75;
            var56 *= 0.75;
        }
        if var55 < -max_speed {
            var55 = -max_speed;
        }
        if var55 > max_speed {
            var55 = max_speed;
        }
        if var56 < -max_speed {
            var56 = -max_speed;
        }
        if var56 > max_speed {
            var56 = max_speed;
        }
        self.minecart_move(m, var55, 0.0, var56);
        if a[0][1] != 0 && floor_d(m.base.x) - x == a[0][0] && floor_d(m.base.z) - z == a[0][2] {
            let (px, py, pz) = (m.base.x, m.base.y + a[0][1] as f64, m.base.z);
            m.base.set_position(px, py, pz);
        } else if a[1][1] != 0 && floor_d(m.base.x) - x == a[1][0] && floor_d(m.base.z) - z == a[1][2] {
            let (px, py, pz) = (m.base.x, m.base.y + a[1][1] as f64, m.base.z);
            m.base.set_position(px, py, pz);
        }
        self.minecart_apply_slowdown(m);
        let var38 = self.snap_position_to_rail(m.base.x, m.base.y, m.base.z);
        if let (Some(v38), Some(v10)) = (var38, var10) {
            let var39 = (v10.1 - v38.1) * 0.05;
            var22 = (m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z).sqrt();
            if var22 > 0.0 {
                m.base.velocity_x = m.base.velocity_x / var22 * (var22 + var39);
                m.base.velocity_z = m.base.velocity_z / var22 * (var22 + var39);
            }
            let (px, pz) = (m.base.x, m.base.z);
            m.base.set_position(px, v38.1, pz);
        }
        let var57 = floor_d(m.base.x);
        let var40 = floor_d(m.base.z);
        if var57 != x || var40 != z {
            var22 = (m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z).sqrt();
            m.base.velocity_x = var22 * (var57 - x) as f64;
            m.base.velocity_z = var22 * (var40 - z) as f64;
        }
        if powered {
            let var41 = (m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z).sqrt();
            if var41 > 0.01 {
                let var43 = 0.06;
                m.base.velocity_x += m.base.velocity_x / var41 * var43;
                m.base.velocity_z += m.base.velocity_z / var41 * var43;
            } else if metadata == 1 {
                if self.is_solid_block(x - 1, y, z) {
                    m.base.velocity_x = 0.02;
                } else if self.is_solid_block(x + 1, y, z) {
                    m.base.velocity_x = -0.02;
                }
            } else if metadata == 0 {
                if self.is_solid_block(x, y, z - 1) {
                    m.base.velocity_z = 0.02;
                } else if self.is_solid_block(x, y, z + 1) {
                    m.base.velocity_z = -0.02;
                }
            }
        }
    }

    /// `MinecartEntity.applySlowdown()` (a chest cart's: `InventoryMinecartEntity.applySlowdown`).
    fn minecart_apply_slowdown(&mut self, m: &mut MinecartEntity) {
        if m.variant == 2 {
            // FurnaceMinecartEntity.applySlowdown, then MinecartEntity's
            let mut d = m.push_x * m.push_x + m.push_z * m.push_z;
            if d > 1.0E-4 {
                d = crate::math_helper::sqrt_d(d) as f64;
                m.push_x /= d;
                m.push_z /= d;
                let var3 = 0.05;
                m.base.velocity_x *= 0.8f32 as f64;
                m.base.velocity_y *= 0.0;
                m.base.velocity_z *= 0.8f32 as f64;
                m.base.velocity_x += m.push_x * var3;
                m.base.velocity_z += m.push_z * var3;
            } else {
                m.base.velocity_x *= 0.98f32 as f64;
                m.base.velocity_y *= 0.0;
                m.base.velocity_z *= 0.98f32 as f64;
            }
        }
        if matches!(m.variant, 1 | 5) {
            // 15 - InventoryMenu.getAnalogSignal(inventory): the comparator signal of the cart's contents
            let signal = analog_signal(&m.items, m.items.len(), 64);
            let f = 0.98f32 + (15 - signal) as f32 * 0.001f32;
            m.base.velocity_x *= f as f64;
            m.base.velocity_y *= 0.0;
            m.base.velocity_z *= f as f64;
        } else if m.base.rider.is_some() {
            m.base.velocity_x *= 0.997f32 as f64;
            m.base.velocity_y *= 0.0;
            m.base.velocity_z *= 0.997f32 as f64;
        } else {
            m.base.velocity_x *= 0.96f32 as f64;
            m.base.velocity_y *= 0.0;
            m.base.velocity_z *= 0.96f32 as f64;
        }
    }

    /// `MinecartEntity.tick()` on the server.
    pub(super) fn minecart_tick(&mut self, m: &mut MinecartEntity) {
        if !self.portal_resume {
            // (World.tickEntity: lastYaw / lastPitch)
            m.last_yaw = m.base.yaw;
            m.last_pitch = m.pitch;
            if m.damaged_timer > 0 {
                m.damaged_timer -= 1;
                m.synced_touched |= 1;
            }
            if m.damage > 0.0 {
                m.damage -= 1.0;
                m.synced_touched |= 4;
            }
            if m.base.y < self.void_y() {
                self.minecart_remove(m);
            }
            // the portal step (the nether is allowed; a rider does not count)
            if !self.empty_for_missing && Self::portal_step(&mut m.base, false, self.nether_allowed) {
                // Entity.changeDimension: the cart as it is now goes over, this one is removed
                self.queue_dimension_change(Entity::Minecart(m.clone()));
                m.base.removed = true;
                return;
            }
        }
        self.portal_resume = false;
        m.last_x = m.base.x;
        m.last_y = m.base.y;
        m.last_z = m.base.z;
        m.base.velocity_y -= 0.04f32 as f64;
        let x = floor_d(m.base.x);
        let mut y = floor_d(m.base.y);
        let z = floor_d(m.base.z);
        if self.rail_at(x, y - 1, z) {
            y -= 1;
        }
        let max = 0.4;
        let accel = 0.0078125;
        let id = self.get_block(x, y, z);
        if is_rail(id) {
            let meta = self.get_block_metadata(x, y, z);
            self.minecart_move_on_rail(m, x, y, z, max, accel, id, meta);
            if m.variant == 2 {
                Self::furnace_cart_after_rail(m);
            }
            if id == 157 {
                self.minecart_on_activator_rail(m, (meta & 8) != 0);
            }
        } else {
            self.minecart_move_off_rail(m, max);
        }
        let mut hz = Vec::new();
        self.check_block_collisions(&mut m.base, &mut hz);
        // (NP4, unreachable: `check_block_collisions` pushes only these three)
        assert!(hz.iter().all(|h| matches!(h, crate::entity::HazardOp::Cactus | crate::entity::HazardOp::Portal | crate::entity::HazardOp::EndPortal)), "a minecart meeting {hz:?} is not ported");
        for h in hz {
            match h {
                // PortalBlock.onEntityCollision
                crate::entity::HazardOp::Portal => m.base.on_portal_block_collision(m.last_x, m.last_z),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1)
                    self.queue_end_portal_change(Entity::Minecart(m.clone()));
                    m.base.removed = true;
                    return;
                }
                _ => {
                    self.minecart_take_damage(m, 1.0, None);
                }
            }
        }
        self.minecart_tick_rest(m);
    }

    /// What `MinecartEntity.tick()` does after `checkBlockCollisions`: the angles, the push of the carts around, the rider, the kind's own tick.
    /// It also runs on the old cart in the destination of an end portal ([`World::end_portal_tail`]).
    pub(super) fn minecart_tick_rest(&mut self, m: &mut MinecartEntity) {
        m.pitch = 0.0;
        let var23 = m.last_x - m.base.x;
        let var11 = m.last_z - m.base.z;
        if var23 * var23 + var11 * var11 > 0.001 {
            m.base.yaw = (mc_jvm::strict_trig::atan2(var11, var23) * 180.0 / std::f64::consts::PI) as f32;
            if m.flipped {
                m.base.yaw += 180.0f32;
            }
        }
        let var13 = wrap_degrees_f(m.base.yaw - m.last_yaw) as f64;
        if !(-170.0..170.0).contains(&var13) {
            m.base.yaw += 180.0f32;
            m.flipped = !m.flipped;
        }
        m.base.yaw %= 360.0f32;
        m.pitch %= 360.0f32;
        let g = 0.2f32 as f64;
        for id in self.entities_in_box(Some(m.base.id), &m.base.shape.grown(g, 0.0, g)) {
            if Some(id) != m.base.rider && matches!(self.entity_map.get(&id), Some(e) if e.is_pushable() && matches!(e, Entity::Minecart(_))) {
                self.minecart_push_cart(id, m);
            }
        }
        if let Some(r) = m.base.rider {
            if self.entity_map.get(&r).is_none_or(|e| e.base().removed) {
                if let Some(re) = self.entity_map.get_mut(&r) {
                    if re.base().vehicle == Some(m.base.id) {
                        re.base_mut().vehicle = None;
                    }
                }
                m.base.rider = None;
            }
        }
        match m.variant {
            // SpawnerMinecartEntity.tick: `spawner.tick()` after the cart's own tick, at the cart's floored position
            4 => {
                if let Some(mut s) = m.spawner.take() {
                    let (x, y, z) = (floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
                    self.spawner_tick(&mut s, x, y, z, super::mob_spawner::SpawnerOwner::Cart(m.base.network_id));
                    m.spawner = Some(s);
                }
            }
            // FurnaceMinecartEntity.tick (after MinecartEntity.tick)
            2 => {
                if m.fuel > 0 {
                    m.fuel -= 1;
                }
                if m.fuel <= 0 {
                    m.push_x = 0.0;
                    m.push_z = 0.0;
                }
                m.lit = m.fuel > 0;
                if m.lit {
                    // (the smoke particle is the client's; its draw is the cart's)
                    m.random.next_int_bounded(4);
                }
            }
            // TntMinecartEntity.tick
            3 => {
                if m.fuse_ticks > 0 {
                    m.fuse_ticks -= 1;
                } else if m.fuse_ticks == 0 {
                    let d = m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z;
                    self.tnt_cart_explode(m, d, None);
                }
                if m.base.colliding_horizontally {
                    let d = m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z;
                    if d >= 0.01f32 as f64 {
                        self.tnt_cart_explode(m, d, None);
                    }
                }
            }
            // HopperMinecartEntity.tick
            5 if !m.base.removed && m.hopper_enabled => {
                m.transfer_cooldown -= 1;
                if m.transfer_cooldown <= 0 {
                    m.transfer_cooldown = 0;
                    if self.hopper_cart_transfer(m) {
                        m.transfer_cooldown = 4;
                    }
                }
            }
            _ => {}
        }
    }

    /// `FurnaceMinecartEntity.moveOnRail`, after `MinecartEntity`'s: the push direction follows the cart's velocity (or is
    /// dropped when the cart goes against it).
    fn furnace_cart_after_rail(m: &mut MinecartEntity) {
        let mut d = m.push_x * m.push_x + m.push_z * m.push_z;
        if d > 1.0E-4 && m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z > 0.001 {
            d = crate::math_helper::sqrt_d(d) as f64;
            m.push_x /= d;
            m.push_z /= d;
            if m.push_x * m.base.velocity_x + m.push_z * m.base.velocity_z < 0.0 {
                m.push_x = 0.0;
                m.push_z = 0.0;
            } else {
                m.push_x = m.base.velocity_x;
                m.push_z = m.base.velocity_z;
            }
        }
    }

    /// `onActivatorRail(x, y, z, powered)`: a hopper cart is enabled while the rail is not powered; a TNT cart is primed by
    /// a powered rail.
    fn minecart_on_activator_rail(&mut self, m: &mut MinecartEntity, powered: bool) {
        match m.variant {
            5 => {
                let enabled = !powered;
                if enabled != m.hopper_enabled {
                    m.hopper_enabled = enabled;
                }
            }
            3 if powered && m.fuse_ticks < 0 => self.tnt_cart_prime(m),
            _ => {}
        }
    }

    /// `TntMinecartEntity.prime()` on a server: the fuse, the entity event 10, the fuse sound (at the cart's position
    /// less its eye height).
    fn tnt_cart_prime(&mut self, m: &mut MinecartEntity) {
        m.fuse_ticks = 80;
        self.entity_notify(EntityEvent::Status { entity: m.base.network_id, status: 10 });
        self.entity_notify(EntityEvent::Sound {
            name: "random.fuse",
            x: m.base.x,
            y: m.base.y - m.base.eye_height as f64,
            z: m.base.z,
            volume: 1.0f32,
            pitch: 1.0f32,
            except: None,
        });
    }

    /// `TntMinecartEntity.explode(distance)`: power 4 and up to 7.5 with the speed, the cart is removed. (`distance` is
    /// the squared speed.)
    /// `attacker`: the player whose hit broke the cart; he is out of the world's entity map while his packet is handled, and
    /// the blast reaches him all the same (a copy of him is put in for the explosion and taken back).
    fn tnt_cart_explode(&mut self, m: &mut MinecartEntity, distance: f64, attacker: Option<&mut PlayerEntity>) {
        let mut v = distance.sqrt();
        if v > 5.0 {
            v = 5.0;
        }
        let power = (4.0 + m.random.next_double() * 1.5 * v) as f32;
        let before = self.cart_blast.replace(m.fuse_ticks > -1);
        let mut away = attacker.filter(|p| !self.entity_map.contains_key(&p.base.id));
        if let Some(p) = &away {
            self.entity_map.insert(p.base.id, Entity::Player(Box::new((**p).clone())));
        }
        // the cart is hit by what its blast sets off (a chain that comes back to it): its copy in the world takes its state
        // for that and gives it back
        let synced = match self.entity_map.get_mut(&m.base.id) {
            Some(Entity::Minecart(c)) => {
                *c = m.clone();
                true
            }
            _ => false,
        };
        self.explosion_drop_all_next = self.backports.is(mc_backports::Feature::ExplosionDrops);
        self.bedrock_blast_next = self.bedrock_tnt.is_some();
        self.explode(Some(m.base.id), m.base.x, m.base.y, m.base.z, power);
        if synced {
            if let Some(Entity::Minecart(c)) = self.entity_map.get(&m.base.id) {
                *m = c.clone();
            }
        }
        if let Some(p) = away.as_mut() {
            if let Some(Entity::Player(hurt)) = self.entity_map.remove(&p.base.id) {
                **p = *hurt;
            }
        }
        self.cart_blast = before;
        self.minecart_remove(m);
    }

    /// `MinecartEntity.remove()`: removed (a chest cart scatters its contents first, see [`World::minecart_remove_inventory`]).
    fn minecart_remove(&mut self, m: &mut MinecartEntity) {
        if matches!(m.variant, 1 | 5) {
            self.minecart_remove_inventory(m);
        }
        m.base.removed = true;
    }

    /// `InventoryMinecartEntity.remove()`'s drop of the contents (the stacks are emptied as they are dropped).
    fn minecart_remove_inventory(&mut self, m: &mut MinecartEntity) {
        for slot in 0..m.items.len() {
            let Some(mut st) = m.items[slot].take() else { continue };
            let fx = m.random.next_float() * 0.8f32 + 0.1f32;
            let fy = m.random.next_float() * 0.8f32 + 0.1f32;
            let fz = m.random.next_float() * 0.8f32 + 0.1f32;
            while st.size > 0 {
                let mut n = m.random.next_int_bounded(21) + 10;
                if n > st.size {
                    n = st.size;
                }
                st.size -= n;
                let mut stack = ItemStack::new(st.id, n, st.metadata);
                stack.nbt = st.nbt.clone();
                let mut it = crate::entity::ItemEntity::new(m.base.x + fx as f64, m.base.y + fy as f64, m.base.z + fz as f64, stack);
                it.base.velocity_x = (m.random.next_gaussian() as f32 * 0.05f32) as f64;
                it.base.velocity_y = (m.random.next_gaussian() as f32 * 0.05f32 + 0.2f32) as f64;
                it.base.velocity_z = (m.random.next_gaussian() as f32 * 0.05f32) as f64;
                it.velocity_set = true;
                self.add_entity(Entity::Item(it));
            }
            // (the emptied stack stays in the slot, size 0: the second pass draws for it)
            m.items[slot] = Some(st);
        }
    }

    /// `MinecartEntity.takeDamage(source, amount)` (a server): the swing and the damage; broken (dropped) by a creative
    /// player's hit at once or past 40. `creative`: the attacker is a creative-mode player.
    pub fn minecart_take_damage(&mut self, m: &mut MinecartEntity, amount: f32, attacker: Option<&mut PlayerEntity>) -> bool {
        self.minecart_take_damage_src(m, amount, attacker, CartHit::default())
    }

    /// [`World::minecart_take_damage`] from a source with `isFire()` / `isExplosive()` as given.
    pub fn minecart_take_damage_src(&mut self, m: &mut MinecartEntity, amount: f32, attacker: Option<&mut PlayerEntity>, src: CartHit) -> bool {
        let mut attacker = attacker;
        let creative = attacker.as_ref().is_some_and(|a| a.abilities.creative_mode);
        if m.base.removed {
            return true;
        }
        if m.base.invulnerable {
            return false;
        }
        m.swing_direction = -m.swing_direction;
        m.synced_touched |= 2;
        if m.damaged_timer != 10 {
            m.synced_touched |= 1;
        }
        m.damaged_timer = 10;
        m.base.damaged = true;
        if amount * 10.0f32 != 0.0 {
            m.synced_touched |= 4;
        }
        m.damage += amount * 10.0f32;
        if creative || m.damage > 40.0f32 {
            if let Some(r) = m.base.rider {
                self.rider_remount(r, m.base.id, m.base.network_id, attacker.as_deref_mut());
            }
            if creative && m.custom_name.is_none() {
                self.minecart_remove(m);
            } else {
                self.minecart_drop_items(m, src, attacker);
            }
        }
        true
    }

    /// `rider.startRiding(vehicle)` of two entities that are not players, found by network id (the oracle probe mounts them): the deltas are
    /// reset, the rider's old vehicle lets go, the pair is linked.
    pub fn mount_by_network_ids(&mut self, rider: i32, vehicle: i32) {
        let find = |w: &World, nid: i32| w.entity_map.iter().find(|(_, e)| e.base().network_id == nid).map(|(id, _)| *id).expect("the entity to mount");
        let (r, v) = (find(self, rider), find(self, vehicle));
        let old = {
            let rb = self.entity_map.get_mut(&r).expect("the rider").base_mut();
            rb.riding_pitch_delta = 0.0;
            rb.riding_yaw_delta = 0.0;
            rb.vehicle.replace(v)
        };
        if let Some(o) = old.and_then(|o| self.entity_map.get_mut(&o)) {
            o.base_mut().rider = None;
        }
        self.entity_map.get_mut(&v).expect("the vehicle").base_mut().rider = Some(r);
    }

    /// `rider.startRiding(vehicle)` of the vehicle the rider is on already (a destroyed vehicle's rider is put back on it
    /// first: the attach packet and the teleport follow for a player).
    pub(super) fn rider_remount(&mut self, rider: u64, vehicle: u64, vehicle_nid: i32, attacker: Option<&mut PlayerEntity>) {
        // (the vehicle is being ticked, out of the map: its network id goes in the attach packet all the same)
        self.vehicle_nid_hint = Some((vehicle, vehicle_nid));
        if let Some(a) = attacker.filter(|a| a.base.id == rider) {
            self.player_start_riding(a, Some(vehicle));
            self.vehicle_nid_hint = None;
            return;
        }
        // (a player stays in the map while it mounts: the attach event reaches the tracker at once)
        if let Some(Entity::Player(mut p)) = self.entity_map.get(&rider).cloned() {
            self.player_start_riding(&mut p, Some(vehicle));
            self.entity_map.insert(rider, Entity::Player(p));
            self.vehicle_nid_hint = None;
            return;
        }
        match self.entity_map.remove(&rider) {
            Some(Entity::Player(_)) => unreachable!("handled above"),
            // Entity.startRiding(vehicle) of a mob that rides it already: the deltas are reset
            Some(mut other) => {
                other.base_mut().riding_pitch_delta = 0.0;
                other.base_mut().riding_yaw_delta = 0.0;
                self.entity_map.insert(rider, other);
            }
            None => {}
        }
        self.vehicle_nid_hint = None;
    }

    /// `MinecartEntity.dropItems(source)`: removed, a minecart item dropped (named like the cart); then the kind's: the
    /// contents again (`InventoryMinecartEntity`: all emptied, the draws only) and a chest or a hopper block, a furnace
    /// (unless the source is an explosion), a TNT block (likewise) and the explosion of a TNT cart.
    fn minecart_drop_items(&mut self, m: &mut MinecartEntity, src: CartHit, attacker: Option<&mut PlayerEntity>) {
        // (InventoryMinecartEntity.dropItems -> MinecartEntity.dropItems -> remove(): the contents scatter in remove())
        self.minecart_remove(m);
        let mut st = ItemStack::new(MINECART_ITEM, 1, 0);
        if let Some(name) = &m.custom_name {
            crate::anvil::set_name(&mut st, name);
        }
        let base = m.base.clone();
        self.entity_drop_stack(&base, st, 0.0);
        if matches!(m.variant, 1 | 5) {
            // InventoryMinecartEntity.dropItems: the contents again (all emptied: the draws only)
            for slot in 0..m.items.len() {
                if m.items[slot].is_some() {
                    m.random.next_float();
                    m.random.next_float();
                    m.random.next_float();
                }
            }
        }
        match m.variant {
            1 => self.entity_drop_stack(&base, ItemStack::new(54, 1, 0), 0.0),
            5 => self.entity_drop_stack(&base, ItemStack::new(154, 1, 0), 0.0),
            2 => {
                if !src.explosive {
                    self.entity_drop_stack(&base, ItemStack::new(61, 1, 0), 0.0);
                }
            }
            3 => {
                let speed = m.base.velocity_x * m.base.velocity_x + m.base.velocity_z * m.base.velocity_z;
                if !src.explosive {
                    self.entity_drop_stack(&base, ItemStack::new(46, 1, 0), 0.0);
                }
                if src.fire || src.explosive || speed >= 0.01f32 as f64 {
                    self.tnt_cart_explode(m, speed, attacker);
                }
            }
            _ => {}
        }
    }

    /// `MinecartEntity.push(entity)` where `entity` is another cart: the pusher is `m` (being ticked), `this` is the cart
    /// `other` in the world.
    fn minecart_push_cart(&mut self, other: u64, m: &mut MinecartEntity) {
        let made = self.minecart_push_cart_counted(other, m);
        self.vec3_pool.create_n(made);
    }

    /// [`World::minecart_push_cart`], returning the vectors the original takes from its pool: two `create` and two `normalize` once the
    /// carts are apart by 0.01 or more (before the angle test).
    fn minecart_push_cart_counted(&mut self, other: u64, m: &mut MinecartEntity) -> usize {
        let Some(Entity::Minecart(o)) = self.entity_map.get_mut(&other) else { return 0 };
        // this = o, entity = m
        if Some(m.base.id) == o.base.rider {
            return 0;
        }
        let dx = m.base.x - o.base.x;
        let dz = m.base.z - o.base.z;
        let d = dx * dx + dz * dz;
        if d >= 1.0E-4f32 as f64 {
            let d = crate::math_helper::sqrt_d(d) as f64;
            let nx = dx / d;
            let nz = dz / d;
            let mut f = 1.0 / d;
            if f > 1.0 {
                f = 1.0;
            }
            let mut dx = nx * f;
            let mut dz = nz * f;
            dx *= 0.1f32 as f64;
            dz *= 0.1f32 as f64;
            dx *= (1.0f32 - 0.0f32) as f64;
            dz *= (1.0f32 - 0.0f32) as f64;
            let var26 = dx * 0.5;
            let var31 = dz * 0.5;
            // entity instanceof MinecartEntity
            let ox = m.base.x - o.base.x;
            let oz = m.base.z - o.base.z;
            // (Vec3d.normalize takes `MathHelper.sqrt(double)`: a float)
            let len = crate::math_helper::sqrt_d(ox * ox + oz * oz) as f64;
            // Vec3d.normalize: a zero vector stays zero
            let (n1x, n1z) = if len < 1.0E-4 { (0.0, 0.0) } else { (ox / len, oz / len) };
            let yawr = o.base.yaw * std::f32::consts::PI / 180.0f32;
            let (cx, cz) = (crate::math_helper::cos(yawr) as f64, crate::math_helper::sin(yawr) as f64);
            let l2 = crate::math_helper::sqrt_d(cx * cx + cz * cz) as f64;
            let (n2x, n2z) = if l2 < 1.0E-4 { (0.0, 0.0) } else { (cx / l2, cz / l2) };
            let var16 = (n1x * n2x + n1z * n2z).abs();
            if var16 < 0.8f32 as f64 {
                return 4;
            }
            let mut var18 = m.base.velocity_x + o.base.velocity_x;
            let mut var20 = m.base.velocity_z + o.base.velocity_z;
            let (mt, ot) = (Self::cart_type(m.variant), Self::cart_type(o.variant));
            if mt == 2 && ot != 2 {
                o.base.velocity_x *= 0.2f32 as f64;
                o.base.velocity_z *= 0.2f32 as f64;
                o.add_velocity(m.base.velocity_x - var26, 0.0, m.base.velocity_z - var31);
                m.base.velocity_x *= 0.95f32 as f64;
                m.base.velocity_z *= 0.95f32 as f64;
            } else if mt != 2 && ot == 2 {
                m.base.velocity_x *= 0.2f32 as f64;
                m.base.velocity_z *= 0.2f32 as f64;
                m.add_velocity(o.base.velocity_x + var26, 0.0, o.base.velocity_z + var31);
                o.base.velocity_x *= 0.95f32 as f64;
                o.base.velocity_z *= 0.95f32 as f64;
            } else {
                var18 /= 2.0;
                var20 /= 2.0;
                o.base.velocity_x *= 0.2f32 as f64;
                o.base.velocity_z *= 0.2f32 as f64;
                o.add_velocity(var18 - var26, 0.0, var20 - var31);
                m.base.velocity_x *= 0.2f32 as f64;
                m.base.velocity_z *= 0.2f32 as f64;
                m.add_velocity(var18 + var26, 0.0, var20 + var31);
            }
            return 4;
        }
        0
    }

    /// `getMinecartType()`.
    fn cart_type(variant: i32) -> i32 {
        variant
    }

    /// `MinecartEntity.push(pusher)` for a living pusher (a mob or a player standing against the cart, from
    /// `LivingEntity.pushAwayCollidingEntities`): the cart is `cart`; the pusher's base and whether it is a player or an
    /// iron golem are given.
    pub(super) fn minecart_push_living(&mut self, cart: u64, pusher: &mut EntityBase, player_or_golem: bool) {
        let Some(Entity::Minecart(o)) = self.entity_map.get_mut(&cart) else { return };
        if Some(pusher.id) == o.base.rider {
            return;
        }
        let moving = o.base.velocity_x * o.base.velocity_x + o.base.velocity_z * o.base.velocity_z > 0.01;
        // a mob (not a player or an iron golem) climbs into a moving rideable cart with nothing in it: Entity.startRiding(cart)
        if !player_or_golem && o.variant == 0 && moving && o.base.rider.is_none() && pusher.vehicle.is_none() {
            pusher.riding_pitch_delta = 0.0;
            pusher.riding_yaw_delta = 0.0;
            pusher.vehicle = Some(cart);
            o.base.rider = Some(pusher.id);
        }
        let dx = pusher.x - o.base.x;
        let dz = pusher.z - o.base.z;
        let d = dx * dx + dz * dz;
        if d >= 1.0E-4f32 as f64 {
            let d = crate::math_helper::sqrt_d(d) as f64;
            let nx = dx / d;
            let nz = dz / d;
            let mut f = 1.0 / d;
            if f > 1.0 {
                f = 1.0;
            }
            let mut dx = nx * f;
            let mut dz = nz * f;
            dx *= 0.1f32 as f64;
            dz *= 0.1f32 as f64;
            dx *= (1.0f32 - 0.0f32) as f64;
            dz *= (1.0f32 - 0.0f32) as f64;
            let var26 = dx * 0.5;
            let var31 = dz * 0.5;
            o.add_velocity(-var26, 0.0, -var31);
            pusher.velocity_x += var26 / 4.0;
            pusher.velocity_y += 0.0;
            pusher.velocity_z += var31 / 4.0;
            pusher.velocity_dirty = true;
        }
    }

    // ---- interaction

    /// `interact(player)` of the cart: a rideable one takes the player on (unless another player or a mob rides it); a chest
    /// or hopper cart opens its menu; a furnace cart takes coal and is pushed away from the player; a TNT cart does nothing
    /// (`Entity.interact`).
    pub fn minecart_interact(&mut self, p: &mut PlayerEntity, cart: u64) -> bool {
        let Some(Entity::Minecart(m)) = self.entity_map.get(&cart) else { return false };
        let (variant, rider) = (m.variant, m.base.rider);
        match variant {
            1 | 5 => {
                self.entity_notify(EntityEvent::OpenCartMenu { player: p.base.id, cart, hopper: variant == 5 });
                return true;
            }
            2 => {
                // FurnaceMinecartEntity.interact: coal (charcoal too) in hand is burnt, 3600 ticks each
                let sel = p.selected_slot as usize;
                let coal = p.inventory.items[sel].as_ref().is_some_and(|s| s.id == 263);
                let Some(Entity::Minecart(m)) = self.entity_map.get_mut(&cart) else { return false };
                if coal {
                    if !p.abilities.creative_mode {
                        let held = p.inventory.items[sel].as_mut().expect("the coal");
                        held.size -= 1;
                        if held.size == 0 {
                            p.inventory.items[sel] = None;
                        }
                    }
                    m.fuel += 3600;
                }
                m.push_x = m.base.x - p.base.x;
                m.push_z = m.base.z - p.base.z;
                return true;
            }
            // Entity.interact: false
            3 => return false,
            0 => {}
            // (NP4, unreachable: a cart is made with variant 0, 1, 2, 3 or 5 - the loader and `minecart_item_variant` - and 5 is above)
            other => panic!("minecart variant {other} is not ported"),
        }
        if let Some(r) = rider {
            if matches!(self.entity_map.get(&r), Some(Entity::Player(_))) && r != p.base.id {
                return true;
            }
            if r != p.base.id {
                return false;
            }
        }
        self.player_start_riding(p, Some(cart));
        true
    }

    /// The slots of an inventory minecart (for a menu over it). `bp_dupe_guards`: a removed cart (one that went through a portal
    /// keeps its items, flagged removed, while its copy lives on in the other dimension) has none.
    pub fn cart_inventory(&self, cart: u64) -> Option<Vec<Option<ItemStack>>> {
        match self.entity_map.get(&cart) {
            Some(Entity::Minecart(m)) if matches!(m.variant, 1 | 5) && !(m.base.removed && self.backports.is(mc_backports::Feature::DupeGuards)) => Some(m.items.clone()),
            _ => None,
        }
    }

    /// Puts the slots of an inventory minecart back after a menu worked on them (`setItem` caps at 64).
    pub fn cart_store_inventory(&mut self, cart: u64, items: &[Option<ItemStack>]) {
        if let Some(Entity::Minecart(m)) = self.entity_map.get_mut(&cart) {
            m.items = items
                .iter()
                .map(|s| {
                    s.clone().map(|mut s| {
                        if s.size > 64 {
                            s.size = 64;
                        }
                        s
                    })
                })
                .collect();
        }
    }

    /// `MinecartItem.type` of a minecart item: the variant made.
    pub(super) fn minecart_item_variant(id: i32) -> i32 {
        match id {
            MINECART_ITEM => 0,
            342 => 1,
            343 => 2,
            407 => 3,
            408 => 5,
            // (NP4, unreachable: `block_item_use_on` routes exactly the five minecart items here)
            other => panic!("the minecart item {other} is not ported"),
        }
    }

    /// `MinecartItem.useOn`: on a rail, a cart of the item's kind is added and the stack shrinks.
    pub fn minecart_item_use_on(&mut self, stack: &mut ItemStack, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if is_rail(id) {
            // (the client's world adds no cart, the stack is used all the same)
            if self.is_multiplayer {
                stack.size -= 1;
                return true;
            }
            let variant = Self::minecart_item_variant(stack.id);
            // (x + 0.5F: a float)
            let m = MinecartEntity::new(variant, (x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64, self.entity_randoms);
            let mut m = m;
            if crate::anvil::has_custom_hover_name(stack) {
                m.custom_name = crate::anvil::custom_hover_name(stack);
            }
            self.add_entity(Entity::Minecart(m));
            stack.size -= 1;
            true
        } else {
            false
        }
    }
}

/// `z + 0.5 + dz * 0.5` as `snapPositionToRail` computes it (`var9 + 0.5 + var12[0][2] * 0.5`).
fn z7_plus(z: i32, d: i32) -> f64 {
    z as f64 + 0.5 + d as f64 * 0.5
}

impl MinecartEntity {
    /// `Entity.addVelocity(dx, dy, dz)`.
    pub fn add_velocity(&mut self, dx: f64, dy: f64, dz: f64) {
        self.base.velocity_x += dx;
        self.base.velocity_y += dy;
        self.base.velocity_z += dz;
        self.base.velocity_dirty = true;
    }
}

#[allow(dead_code)]
fn unused(_: Aabb, _: f64) -> f64 {
    wrap_degrees_d(0.0)
}

/// `InventoryMenu.getAnalogSignal(inventory)` of a container with `size` slots.
fn analog_signal(items: &[Option<ItemStack>], size: usize, max_stack: i32) -> i32 {
    let mut count = 0;
    let mut sum = 0.0f32;
    for s in items.iter().flatten() {
        sum += s.size as f32 / max_stack.min(s.max_size()) as f32;
        count += 1;
    }
    sum /= size as f32;
    crate::math_helper::floor_f(sum * 14.0f32) + if count > 0 { 1 } else { 0 }
}
