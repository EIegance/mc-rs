//! Entities, bug-for-bug: so far `Box` (an axis-aligned box), the movement state `Entity.move` works on, and
//! `FallingBlockEntity`. The world side (collisions, `move`, ticking) is in `world::entities`.
//!
//! Java's float and double fields are kept as such: `width` / `height` / `eyeHeight` are `f32` and enter the
//! double positions through promotion exactly where vanilla's expressions promote them.
//!
//! Extending (mod system, planned, item 3): [`Entity`] is closed on purpose, because every variant is a ported vanilla
//! class. Mods will get one variant holding a trait object, which vanilla code never builds. Data a mod attaches to a
//! vanilla entity goes in an optional extension field that is `None` for every vanilla entity, so ticking, saving and
//! tracking without mods stay as they are.

// Box's tests are kept in vanilla's form: `!(a <= b)` is not `a > b` once a NaN gets in.
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::if_same_then_else)]

/// `Box` (`AxisAlignedBB`): min / max corners.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aabb {
    pub min_x: f64,
    pub min_y: f64,
    pub min_z: f64,
    pub max_x: f64,
    pub max_y: f64,
    pub max_z: f64,
}

impl Aabb {
    pub fn new(min_x: f64, min_y: f64, min_z: f64, max_x: f64, max_y: f64, max_z: f64) -> Self {
        Self { min_x, min_y, min_z, max_x, max_y, max_z }
    }

    /// `expanded(dx, dy, dz)`: grown towards the direction of each component.
    pub fn expanded(&self, dx: f64, dy: f64, dz: f64) -> Self {
        let mut b = *self;
        if dx < 0.0 {
            b.min_x += dx;
        }
        if dx > 0.0 {
            b.max_x += dx;
        }
        if dy < 0.0 {
            b.min_y += dy;
        }
        if dy > 0.0 {
            b.max_y += dy;
        }
        if dz < 0.0 {
            b.min_z += dz;
        }
        if dz > 0.0 {
            b.max_z += dz;
        }
        b
    }

    /// `grown(dx, dy, dz)` (`expand`): grown on every side.
    /// `Box.moved(dx, dy, dz)`: a copy offset.
    pub fn moved(&self, dx: f64, dy: f64, dz: f64) -> Self {
        Self::new(self.min_x + dx, self.min_y + dy, self.min_z + dz, self.max_x + dx, self.max_y + dy, self.max_z + dz)
    }

    pub fn grown(&self, dx: f64, dy: f64, dz: f64) -> Self {
        Self::new(self.min_x - dx, self.min_y - dy, self.min_z - dz, self.max_x + dx, self.max_y + dy, self.max_z + dz)
    }

    /// `clip(from, to)` (`calculateIntercept`): the nearest point where the segment meets a face of the box (faces in
    /// the order min x, max x, min y, max y, min z, max z; ties keep the earlier), or none.
    pub fn clip(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
        self.clip_counted(from, to).0
    }

    /// [`Aabb::clip`] and the number of vectors the original takes from its `Vec3dPool` for it: one for each plane
    /// intersection that exists (`intermediateWith*`, before the bounds test) and the `HitResult`'s copy on a hit.
    pub fn clip_counted(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> (Option<(f64, f64, f64)>, usize) {
        let lim = 1.0E-7f32 as f64;
        let (d0, d1, d2) = (to.0 - from.0, to.1 - from.1, to.2 - from.2);
        let at = |d: f64, s: f64, v: f64| -> Option<(f64, f64, f64)> {
            if d * d < lim {
                return None;
            }
            let k = (v - s) / d;
            if !(k < 0.0) && !(k > 1.0) { Some((from.0 + d0 * k, from.1 + d1 * k, from.2 + d2 * k)) } else { None }
        };
        let in_x = |p: &(f64, f64, f64)| p.1 >= self.min_y && p.1 <= self.max_y && p.2 >= self.min_z && p.2 <= self.max_z;
        let in_y = |p: &(f64, f64, f64)| p.0 >= self.min_x && p.0 <= self.max_x && p.2 >= self.min_z && p.2 <= self.max_z;
        let in_z = |p: &(f64, f64, f64)| p.0 >= self.min_x && p.0 <= self.max_x && p.1 >= self.min_y && p.1 <= self.max_y;
        let raw = [at(d0, from.0, self.min_x), at(d0, from.0, self.max_x), at(d1, from.1, self.min_y), at(d1, from.1, self.max_y), at(d2, from.2, self.min_z), at(d2, from.2, self.max_z)];
        let made = raw.iter().flatten().count();
        let cands = [raw[0].filter(in_x), raw[1].filter(in_x), raw[2].filter(in_y), raw[3].filter(in_y), raw[4].filter(in_z), raw[5].filter(in_z)];
        let dist = |p: &(f64, f64, f64)| (p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2);
        let mut best: Option<(f64, f64, f64)> = None;
        for c in cands.into_iter().flatten() {
            if best.is_none_or(|b| dist(&c) < dist(&b)) {
                best = Some(c);
            }
        }
        (best, made + usize::from(best.is_some()))
    }

    /// `contract(dx, dy, dz)`: shrunk on every side.
    pub fn contract(&self, dx: f64, dy: f64, dz: f64) -> Self {
        Self::new(self.min_x + dx, self.min_y + dy, self.min_z + dz, self.max_x - dx, self.max_y - dy, self.max_z - dz)
    }

    /// `move(dx, dy, dz)` (in place).
    pub fn move_by(&mut self, dx: f64, dy: f64, dz: f64) {
        self.min_x += dx;
        self.min_y += dy;
        self.min_z += dz;
        self.max_x += dx;
        self.max_y += dy;
        self.max_z += dz;
    }

    /// `intersects(box)`: open on every face.
    pub fn intersects(&self, b: &Aabb) -> bool {
        if b.max_x <= self.min_x || b.min_x >= self.max_x {
            false
        } else if b.max_y <= self.min_y || b.min_y >= self.max_y {
            false
        } else {
            !(b.max_z <= self.min_z) && !(b.min_z >= self.max_z)
        }
    }

    /// `intersectX(box, limit)` (`calculateXOffset`): `limit` clipped so `b` moving along x stops at this box.
    pub fn intersect_x(&self, b: &Aabb, mut limit: f64) -> f64 {
        if b.max_y <= self.min_y || b.min_y >= self.max_y {
            return limit;
        }
        if !(b.max_z <= self.min_z) && !(b.min_z >= self.max_z) {
            if limit > 0.0 && b.max_x <= self.min_x {
                let d = self.min_x - b.max_x;
                if d < limit {
                    limit = d;
                }
            }
            if limit < 0.0 && b.min_x >= self.max_x {
                let d = self.max_x - b.min_x;
                if d > limit {
                    limit = d;
                }
            }
        }
        limit
    }

    /// `intersectY(box, limit)`.
    pub fn intersect_y(&self, b: &Aabb, mut limit: f64) -> f64 {
        if b.max_x <= self.min_x || b.min_x >= self.max_x {
            return limit;
        }
        if !(b.max_z <= self.min_z) && !(b.min_z >= self.max_z) {
            if limit > 0.0 && b.max_y <= self.min_y {
                let d = self.min_y - b.max_y;
                if d < limit {
                    limit = d;
                }
            }
            if limit < 0.0 && b.min_y >= self.max_y {
                let d = self.max_y - b.min_y;
                if d > limit {
                    limit = d;
                }
            }
        }
        limit
    }

    /// `intersectZ(box, limit)`.
    pub fn intersect_z(&self, b: &Aabb, mut limit: f64) -> f64 {
        if b.max_x <= self.min_x || b.min_x >= self.max_x {
            return limit;
        }
        if !(b.max_y <= self.min_y) && !(b.min_y >= self.max_y) {
            if limit > 0.0 && b.max_z <= self.min_z {
                let d = self.min_z - b.max_z;
                if d < limit {
                    limit = d;
                }
            }
            if limit < 0.0 && b.min_z >= self.max_z {
                let d = self.max_z - b.min_z;
                if d > limit {
                    limit = d;
                }
            }
        }
        limit
    }
}

/// The `Entity` fields `move` reads and writes.
#[derive(Debug)]
pub struct EntityBase {
    /// Identity in the world (stands in for the Java object reference), assigned by `World::add_entity`.
    pub id: u64,
    /// `Entity.networkId` (the static counter's value at construction; what packets name the entity by).
    pub network_id: i32,
    /// `velocityDirty`, `damaged` (the tracker sends the velocity), `teleporting`.
    pub velocity_dirty: bool,
    pub damaged: bool,
    pub teleporting: bool,
    /// Bit 0 of synced data 0 (`setFlag(0, onFireTimer > 0)`, set by `baseTick`).
    pub fire_flag: bool,
    /// Bit 5 of synced data 0 (`setInvisible`, set by the invisibility status effect).
    pub invisible: bool,
    /// The values `fire_flag` took since the tracker last looked (each change; the synced data entry is marked dirty by
    /// every `update` that changes it, also when the value is back to the one last sent).
    pub fire_flag_history: Vec<bool>,
    /// The values the sneaking flag took since the tracker last looked (as `fire_flag_history`).
    pub sneak_history: Vec<bool>,
    /// What `Entity.writeNbt` keeps besides the position: `uuid` (random in the original, unobservable), `invulnerable`,
    /// `portalCooldown`, `dimension`.
    pub uuid: (i64, i64),
    pub invulnerable: bool,
    pub portal_cooldown: i32,
    pub dimension: i32,
    /// `inPortal`, `portalTime` and `facing` (`getLastPortalFacing`: the side the entity first touched a portal from),
    /// and whether this is a player (`getMaxNetherPortalTime` 80, or 0 when invulnerable; `getPortalCooldown` 10;
    /// other entities 0 and 900).
    pub in_portal: bool,
    pub portal_time: i32,
    pub facing: i32,
    pub portal_player: bool,
    pub yaw: f32,
    pub first_tick: bool,
    /// `inChunk`, `chunkX`, `chunkY` (the section, clamped to 0..15 when added), `chunkZ`.
    pub in_chunk: bool,
    pub chunk_x: i32,
    pub chunk_y: i32,
    pub chunk_z: i32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// `prevX / Y / Z` (vanilla's name: the position the renderers interpolate from): `World.tickEntity` sets them to the position
    /// before every tick of the entity.
    pub prev_x: f64,
    pub prev_y: f64,
    pub prev_z: f64,
    pub velocity_x: f64,
    pub velocity_y: f64,
    pub velocity_z: f64,
    pub shape: Aabb,
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub eye_height_sneak_offset: f32,
    /// `Entity.inWater` as `Entity.move` reads it for `isInWaterOrRain` (the burning check): a boat or a firework rocket copies its own
    /// flag here before it moves; the other movers of `move_entity_ex` never set `inWater` (an item's and an orb's
    /// `checkWaterCollisions` is overridden, a minecart and a TNT do not tick `Entity`).
    pub in_water: bool,
    /// The entity flags `setSneaking` (1), `setSprinting` (3) and `setUsingItem` (4) set (players only).
    pub sneaking: bool,
    pub sprinting: bool,
    pub using_item: bool,
    pub step_height: f32,
    pub on_ground: bool,
    pub colliding_horizontally: bool,
    pub colliding_vertically: bool,
    pub colliding: bool,
    pub fall_distance: f32,
    pub in_cobweb: bool,
    /// `immovable` (vanilla's name; true for every entity so far: collisions do not zero the other components).
    pub immovable: bool,
    pub no_clip: bool,
    pub on_fire_timer: i32,
    pub safe_on_fire_time: i32,
    pub immune_to_fire: bool,
    /// `Entity.baseTick`'s portal step found `changeDimension(dimension)` due (a mob or an item): the entity's tick ends there and
    /// the transfer follows ([`crate::world::World::pending_transfers`]).
    pub pending_dimension: Option<i32>,
    /// The cells of `Entity.checkBlockCollisions` that come after the end portal block the entity touched: the loop goes on in the
    /// destination (`changeDimension(1)` switched `Entity.world`), see [`crate::world::World::end_portal_tail`].
    pub portal_rest: Vec<(i32, i32, i32)>,
    /// `Entity.getBreath()` (synced data 1) of an entity that is not a `LivingEntity`: only a saved file changes it from 300
    /// (nothing in the game does), but it is written back and sent. A living entity's is `LivingBase::breath`.
    pub air: i32,
    /// `Entity.pitch` of an item, a falling block, primed TNT, an experience orb, an end crystal or a hanging entity: as read.
    /// (The other entities have a pitch of their own.)
    pub pitch: f32,
    /// The entity touched an end portal block while a piston moved it (`MovingBlockEntity.moveEntities` -> `Entity.move`): in the destination only
    /// the rest of that move is run, not the rest of the tick of its own ([`crate::world::World::end_portal_tail`]).
    pub move_only_tail: bool,
    /// `isInLava()` is false (a magma cube's override): no lava damage, no lava movement.
    pub lava_blind: bool,
    pub removed: bool,
    /// `ticks` (`ticksExisted`).
    pub ticks: i32,
    /// `onCobwebCollision` does nothing (spiders).
    pub ignores_cobweb: bool,
    /// `walkDistance`, `distanceMoved`, `blocksWalkedOn` (step sounds; the last starts at 1).
    pub walk_distance: f32,
    pub distance_moved: f32,
    pub blocks_walked_on: i32,
    /// `vehicle` and `rider` (the entities' world ids), `ridingEntityYawDelta` / `PitchDelta`, `blocksBuilding`.
    pub vehicle: Option<u64>,
    pub rider: Option<u64>,
    pub riding_yaw_delta: f64,
    pub riding_pitch_delta: f64,
    pub blocks_building: bool,
    /// The `fallDistance` `checkFallDamage` handed to `takeFallDamage` on the last move (0: none), for the entities that
    /// override it (a falling anvil).
    pub landed_fall: f32,
}

#[allow(clippy::clone_on_copy)]
impl Clone for EntityBase {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            network_id: self.network_id.clone(),
            velocity_dirty: self.velocity_dirty.clone(),
            damaged: self.damaged.clone(),
            teleporting: self.teleporting.clone(),
            fire_flag: self.fire_flag.clone(),
            invisible: self.invisible.clone(),
            fire_flag_history: self.fire_flag_history.clone(),
            sneak_history: self.sneak_history.clone(),
            uuid: self.uuid.clone(),
            invulnerable: self.invulnerable.clone(),
            portal_cooldown: self.portal_cooldown.clone(),
            dimension: self.dimension.clone(),
            in_portal: self.in_portal.clone(),
            portal_time: self.portal_time.clone(),
            facing: self.facing.clone(),
            portal_player: self.portal_player.clone(),
            yaw: self.yaw.clone(),
            first_tick: self.first_tick.clone(),
            in_chunk: self.in_chunk.clone(),
            chunk_x: self.chunk_x.clone(),
            chunk_y: self.chunk_y.clone(),
            chunk_z: self.chunk_z.clone(),
            x: self.x.clone(),
            y: self.y.clone(),
            z: self.z.clone(),
            prev_x: self.prev_x.clone(),
            prev_y: self.prev_y.clone(),
            prev_z: self.prev_z.clone(),
            velocity_x: self.velocity_x.clone(),
            velocity_y: self.velocity_y.clone(),
            velocity_z: self.velocity_z.clone(),
            shape: self.shape.clone(),
            width: self.width.clone(),
            height: self.height.clone(),
            eye_height: self.eye_height.clone(),
            eye_height_sneak_offset: self.eye_height_sneak_offset.clone(),
            in_water: self.in_water.clone(),
            sneaking: self.sneaking.clone(),
            sprinting: self.sprinting.clone(),
            using_item: self.using_item.clone(),
            step_height: self.step_height.clone(),
            on_ground: self.on_ground.clone(),
            colliding_horizontally: self.colliding_horizontally.clone(),
            colliding_vertically: self.colliding_vertically.clone(),
            colliding: self.colliding.clone(),
            fall_distance: self.fall_distance.clone(),
            in_cobweb: self.in_cobweb.clone(),
            immovable: self.immovable.clone(),
            no_clip: self.no_clip.clone(),
            on_fire_timer: self.on_fire_timer.clone(),
            safe_on_fire_time: self.safe_on_fire_time.clone(),
            immune_to_fire: self.immune_to_fire.clone(),
            pending_dimension: self.pending_dimension.clone(),
            portal_rest: self.portal_rest.clone(),
            air: self.air,
            pitch: self.pitch,
            move_only_tail: self.move_only_tail.clone(),
            lava_blind: self.lava_blind.clone(),
            removed: self.removed.clone(),
            ticks: self.ticks.clone(),
            ignores_cobweb: self.ignores_cobweb.clone(),
            walk_distance: self.walk_distance.clone(),
            distance_moved: self.distance_moved.clone(),
            blocks_walked_on: self.blocks_walked_on.clone(),
            vehicle: self.vehicle.clone(),
            rider: self.rider.clone(),
            riding_yaw_delta: self.riding_yaw_delta.clone(),
            riding_pitch_delta: self.riding_pitch_delta.clone(),
            blocks_building: self.blocks_building.clone(),
            landed_fall: self.landed_fall.clone(),
        }
    }

    /// Field by field, so the buffers `self` holds are reused (the entity tick keeps a scratch copy: `World::tick_entity_with`).
    fn clone_from(&mut self, source: &Self) {
        // (every field named, so a new one is a compile error here)
        let EntityBase {
            id: _,
            network_id: _,
            velocity_dirty: _,
            damaged: _,
            teleporting: _,
            fire_flag: _,
            invisible: _,
            fire_flag_history: _,
            sneak_history: _,
            uuid: _,
            invulnerable: _,
            portal_cooldown: _,
            dimension: _,
            in_portal: _,
            portal_time: _,
            facing: _,
            portal_player: _,
            yaw: _,
            first_tick: _,
            in_chunk: _,
            chunk_x: _,
            chunk_y: _,
            chunk_z: _,
            x: _,
            y: _,
            z: _,
            prev_x: _,
            prev_y: _,
            prev_z: _,
            velocity_x: _,
            velocity_y: _,
            velocity_z: _,
            shape: _,
            width: _,
            height: _,
            eye_height: _,
            eye_height_sneak_offset: _,
            in_water: _,
            sneaking: _,
            sprinting: _,
            using_item: _,
            step_height: _,
            on_ground: _,
            colliding_horizontally: _,
            colliding_vertically: _,
            colliding: _,
            fall_distance: _,
            in_cobweb: _,
            immovable: _,
            no_clip: _,
            on_fire_timer: _,
            safe_on_fire_time: _,
            immune_to_fire: _,
            pending_dimension: _,
            portal_rest: _,
            air: _,
            pitch: _,
            move_only_tail: _,
            lava_blind: _,
            removed: _,
            ticks: _,
            ignores_cobweb: _,
            walk_distance: _,
            distance_moved: _,
            blocks_walked_on: _,
            vehicle: _,
            rider: _,
            riding_yaw_delta: _,
            riding_pitch_delta: _,
            blocks_building: _,
            landed_fall: _,
        } = source;
        self.id.clone_from(&source.id);
        self.network_id.clone_from(&source.network_id);
        self.velocity_dirty.clone_from(&source.velocity_dirty);
        self.damaged.clone_from(&source.damaged);
        self.teleporting.clone_from(&source.teleporting);
        self.fire_flag.clone_from(&source.fire_flag);
        self.invisible.clone_from(&source.invisible);
        self.fire_flag_history.clone_from(&source.fire_flag_history);
        self.sneak_history.clone_from(&source.sneak_history);
        self.uuid.clone_from(&source.uuid);
        self.invulnerable.clone_from(&source.invulnerable);
        self.portal_cooldown.clone_from(&source.portal_cooldown);
        self.dimension.clone_from(&source.dimension);
        self.in_portal.clone_from(&source.in_portal);
        self.portal_time.clone_from(&source.portal_time);
        self.facing.clone_from(&source.facing);
        self.portal_player.clone_from(&source.portal_player);
        self.yaw.clone_from(&source.yaw);
        self.first_tick.clone_from(&source.first_tick);
        self.in_chunk.clone_from(&source.in_chunk);
        self.chunk_x.clone_from(&source.chunk_x);
        self.chunk_y.clone_from(&source.chunk_y);
        self.chunk_z.clone_from(&source.chunk_z);
        self.x.clone_from(&source.x);
        self.y.clone_from(&source.y);
        self.z.clone_from(&source.z);
        self.prev_x.clone_from(&source.prev_x);
        self.prev_y.clone_from(&source.prev_y);
        self.prev_z.clone_from(&source.prev_z);
        self.velocity_x.clone_from(&source.velocity_x);
        self.velocity_y.clone_from(&source.velocity_y);
        self.velocity_z.clone_from(&source.velocity_z);
        self.shape.clone_from(&source.shape);
        self.width.clone_from(&source.width);
        self.height.clone_from(&source.height);
        self.eye_height.clone_from(&source.eye_height);
        self.eye_height_sneak_offset.clone_from(&source.eye_height_sneak_offset);
        self.in_water.clone_from(&source.in_water);
        self.sneaking.clone_from(&source.sneaking);
        self.sprinting.clone_from(&source.sprinting);
        self.using_item.clone_from(&source.using_item);
        self.step_height.clone_from(&source.step_height);
        self.on_ground.clone_from(&source.on_ground);
        self.colliding_horizontally.clone_from(&source.colliding_horizontally);
        self.colliding_vertically.clone_from(&source.colliding_vertically);
        self.colliding.clone_from(&source.colliding);
        self.fall_distance.clone_from(&source.fall_distance);
        self.in_cobweb.clone_from(&source.in_cobweb);
        self.immovable.clone_from(&source.immovable);
        self.no_clip.clone_from(&source.no_clip);
        self.on_fire_timer.clone_from(&source.on_fire_timer);
        self.safe_on_fire_time.clone_from(&source.safe_on_fire_time);
        self.immune_to_fire.clone_from(&source.immune_to_fire);
        self.pending_dimension.clone_from(&source.pending_dimension);
        self.portal_rest.clone_from(&source.portal_rest);
        self.air = source.air;
        self.pitch = source.pitch;
        self.move_only_tail.clone_from(&source.move_only_tail);
        self.lava_blind.clone_from(&source.lava_blind);
        self.removed.clone_from(&source.removed);
        self.ticks.clone_from(&source.ticks);
        self.ignores_cobweb.clone_from(&source.ignores_cobweb);
        self.walk_distance.clone_from(&source.walk_distance);
        self.distance_moved.clone_from(&source.distance_moved);
        self.blocks_walked_on.clone_from(&source.blocks_walked_on);
        self.vehicle.clone_from(&source.vehicle);
        self.rider.clone_from(&source.rider);
        self.riding_yaw_delta.clone_from(&source.riding_yaw_delta);
        self.riding_pitch_delta.clone_from(&source.riding_pitch_delta);
        self.blocks_building.clone_from(&source.blocks_building);
        self.landed_fall.clone_from(&source.landed_fall);
    }
}

impl EntityBase {
    /// `Entity.setFlag(0, burning)`: the synced flag follows, remembering a change.
    pub fn set_fire_flag(&mut self, burning: bool) {
        if self.fire_flag != burning {
            self.fire_flag = burning;
            self.fire_flag_history.push(burning);
        }
    }

    /// `new Entity(world)`: 0.6 x 1.8 at the origin, `immovable`, `safeOnFireTime` 1.
    pub fn new() -> Self {
        let mut e = Self {
            id: 0,
            network_id: 0,
            velocity_dirty: false,
            damaged: false,
            teleporting: false,
            fire_flag: false,
            invisible: false,
            fire_flag_history: Vec::new(),
            sneak_history: Vec::new(),
            uuid: (0, 0),
            invulnerable: false,
            portal_cooldown: 0,
            dimension: 0,
            in_portal: false,
            portal_time: 0,
            facing: 0,
            portal_player: false,
            yaw: 0.0,
            first_tick: true,
            in_chunk: false,
            chunk_x: 0,
            chunk_y: 0,
            chunk_z: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            prev_x: 0.0,
            prev_y: 0.0,
            prev_z: 0.0,
            velocity_x: 0.0,
            velocity_y: 0.0,
            velocity_z: 0.0,
            shape: Aabb::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            width: 0.6,
            height: 1.8,
            eye_height: 0.0,
            eye_height_sneak_offset: 0.0,
            in_water: false,
            sneaking: false,
            sprinting: false,
            using_item: false,
            step_height: 0.0,
            on_ground: false,
            colliding_horizontally: false,
            colliding_vertically: false,
            colliding: false,
            fall_distance: 0.0,
            in_cobweb: false,
            immovable: true,
            no_clip: false,
            on_fire_timer: 0,
            safe_on_fire_time: 1,
            immune_to_fire: false,
            pending_dimension: None,
            portal_rest: Vec::new(),
            air: 300,
            pitch: 0.0,
            move_only_tail: false,
            lava_blind: false,
            removed: false,
            ticks: 0,
            ignores_cobweb: false,
            walk_distance: 0.0,
            distance_moved: 0.0,
            blocks_walked_on: 1,
            vehicle: None,
            rider: None,
            riding_yaw_delta: 0.0,
            riding_pitch_delta: 0.0,
            blocks_building: false,
            landed_fall: 0.0,
        };
        e.set_position(0.0, 0.0, 0.0);
        e
    }

    /// `Entity.getPortalCooldown`: 10 for a player, 900 for the rest.
    pub fn portal_cooldown_len(&self) -> i32 {
        if self.portal_player {
            10
        } else {
            900
        }
    }

    /// `Entity.onPortalCollision` (nothing rides it and it rides nothing): a cooldown still running is renewed; else
    /// the entity is in a portal, facing the side it came from (`last_x`, `last_z`: `lastX`, `lastZ`; set when it first
    /// touches the portal).
    pub fn on_portal_collision(&mut self, last_x: f64, last_z: f64) {
        if self.portal_cooldown > 0 {
            self.portal_cooldown = self.portal_cooldown_len();
        } else {
            let (dx, dz) = (last_x - self.x, last_z - self.z);
            if !self.in_portal {
                // Facings.fromRelativePosition
                self.facing = if (dx as f32).abs() > (dz as f32).abs() {
                    if dx > 0.0 {
                        1
                    } else {
                        3
                    }
                } else if dz > 0.0 {
                    2
                } else {
                    0
                };
            }
            self.in_portal = true;
        }
    }

    /// `PortalBlock.onEntityCollision`: `Entity.onPortalCollision` for an entity with no vehicle and no rider.
    pub fn on_portal_block_collision(&mut self, last_x: f64, last_z: f64) {
        if self.vehicle.is_none() && self.rider.is_none() {
            self.on_portal_collision(last_x, last_z);
        }
    }

    /// `setSize(width, height)` before the first tick (the growing case's `move` only runs after it).
    pub fn set_size(&mut self, width: f32, height: f32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.shape.max_x = self.shape.min_x + self.width as f64;
            self.shape.max_z = self.shape.min_z + self.width as f64;
            self.shape.max_y = self.shape.min_y + self.height as f64;
        }
    }

    /// `setPosition(x, y, z)`: the box from the float half width, eye height and sneak offset.
    pub fn set_position(&mut self, x: f64, y: f64, z: f64) {
        self.x = x;
        self.y = y;
        self.z = z;
        let half = self.width / 2.0;
        let h = self.height;
        let base = y - self.eye_height as f64 + self.eye_height_sneak_offset as f64;
        self.shape = Aabb::new(x - half as f64, base, z - half as f64, x + half as f64, base + h as f64, z + half as f64);
    }
}

impl Default for EntityBase {
    fn default() -> Self {
        Self::new()
    }
}

/// `FallingBlockEntity`.
#[derive(Clone, Debug)]
pub struct FallingBlockEntity {
    pub base: EntityBase,
    pub block: i32,
    pub metadata: i32,
    pub falling_ticks: i32,
    pub dropping: bool,
    pub hurting_entities: bool,
    pub fall_hurt_amount: f32,
    pub max_fall_hurt: i32,
    /// `brokeAnvil`: a falling anvil that wore out on its fall does not land.
    pub broke_anvil: bool,
    /// The entity's own `Random` (the anvil's wear draws from it).
    pub random: mc_jvm::JavaRandom,
    /// `lastX` / `lastY` / `lastZ` (the renderer interpolates from them): the constructor's position, then each tick's start.
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
    /// `FallingBlockEntity.nbt`: the block entity data (`TileEntityData`) a block that has a block entity gets when it lands.
    pub nbt: Option<crate::nbt::NbtCompound>,
}

impl FallingBlockEntity {
    /// `new FallingBlockEntity(world, x, y, z, block, metadata)`: 0.98 x 0.98, eye height half of it.
    pub fn new(x: f64, y: f64, z: f64, block: i32, metadata: i32) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.98, 0.98);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        Self {
            base,
            block,
            metadata,
            falling_ticks: 0,
            dropping: true,
            hurting_entities: false,
            fall_hurt_amount: 2.0,
            max_fall_hurt: 40,
            broke_anvil: false,
            random: mc_jvm::JavaRandom::new(0),
            last_x: x,
            last_y: y,
            last_z: z,
            nbt: None,
        }
    }
}

/// `ItemEntity`: a stack lying in the world; `health` 5; its own `Random` (`Entity.random`, unseeded in vanilla: the
/// oracle pins it, see `World::add_entity`).
#[derive(Clone, Debug)]
pub struct ItemEntity {
    pub base: EntityBase,
    pub stack: crate::item::ItemStack,
    pub age: i32,
    pub pickup_delay: i32,
    pub health: i32,
    pub random: mc_jvm::JavaRandom,
    /// How many times `setItem` ran (each updates and dirties the stack's synced entry).
    pub synced_version: u32,
    /// The creator set the x / z velocity after the constructor's `Math.random` ones (a player's drop).
    pub velocity_set: bool,
    /// `EntityItem.hoverStart` (`bobOffset`): `Math.random() * 2PI` in the original's constructor. Only the client draws it: the
    /// client sets it when it makes the item (the spawn packet 23, or a scene line) and keeps it across rebuilds; the server never
    /// reads it, so the constructor does not draw it.
    pub hover_start: f32,
}

/// The pickup delay of a village show item (a thrown hand-out that is only drawn): it never reaches 0 in its 12 ticks.
pub const SHOW_PICKUP_DELAY: i32 = 32767;

impl ItemEntity {
    /// A village show item (alpha 5 hand-out): not for merging, hoppers or pickup.
    pub fn is_show(&self) -> bool {
        self.pickup_delay > SHOW_PICKUP_DELAY - 1000
    }

    /// `new ItemEntity(world, x, y, z, stack)`: 0.25 x 0.25, rising at 0.2; yaw and x / z velocity come from
    /// `Math.random` in vanilla and are set when it is added.
    pub fn new(x: f64, y: f64, z: f64, stack: crate::item::ItemStack) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        base.velocity_y = 0.2f32 as f64;
        Self { base, stack, age: 0, pickup_delay: 0, health: 5, random: mc_jvm::JavaRandom::new(0), synced_version: 1, velocity_set: false, hover_start: 0.0 }
    }
}

/// `ExperienceOrbEntity`: 0.5 x 0.5 (0.25 x 0.25 when read from NBT: the other constructor), health 5; yaw and
/// velocity from `Math.random` (drawn when it is added); its own `Random` takes the next entity seed. `igniter` is the
/// player it flies to (`PlayerEntity` field: the entity id).
#[derive(Clone, Debug)]
pub struct XpOrbEntity {
    pub base: EntityBase,
    pub render_ticks: i32,
    pub age: i32,
    pub pickup_delay: i32,
    pub health: i32,
    pub xp: i32,
    pub igniter: Option<u64>,
    /// Where the igniter was when last seen (vanilla keeps the entity object: a player gone from the world stays
    /// where it was).
    pub igniter_pos: (f64, f64, f64),
    /// The igniter's `getEyeHeight()` (the server's player: 1.62; a client's players differ, see `OrbPlayer`).
    pub igniter_eye: f32,
    pub last_target_tick: i32,
    pub random: mc_jvm::JavaRandom,
}

impl XpOrbEntity {
    /// `new ExperienceOrbEntity(world, x, y, z, xp)` with the entity's Random seed (the `Math.random` yaw and velocity
    /// are drawn by `World::add_entity`).
    pub fn new(x: f64, y: f64, z: f64, xp: i32, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.5, 0.5);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        Self { base, render_ticks: 0, age: 0, pickup_delay: 0, health: 5, xp, igniter: None, igniter_pos: (0.0, 0.0, 0.0), igniter_eye: 1.62f32, last_target_tick: 0, random: mc_jvm::JavaRandom::new(seed) }
    }

    /// `ExperienceOrbEntity.roundSize(xp)`: the largest orb value not above it (`dropXp` splits by it).
    pub fn round_size(size: i32) -> i32 {
        for v in [2477, 1237, 617, 307, 149, 73, 37, 17, 7, 3] {
            if size >= v {
                return v;
            }
        }
        1
    }
}

/// `LightningBoltEntity` (a `GlobalEntity`: it lives in `World.globalEntities`, not in a chunk): the strike's stage
/// (2 at the start; it strikes while the stage is not negative), `fireAttempts` strikes left, the render seed, and its
/// own `Random` (the next entity seed).
#[derive(Clone, Debug)]
pub struct LightningBolt {
    pub base: EntityBase,
    pub random: mc_jvm::JavaRandom,
    pub stage: i32,
    pub seed: i64,
    pub fire_attempts: i32,
    /// `Entity.inWater` (set by `checkWaterCollisions`).
    pub in_water: bool,
}

/// `PrimedTntEntity`: 0.98 x 0.98, rising at 0.2, fuse 80; its x / z velocity (`Math.random` in vanilla) is set when
/// added.
#[derive(Clone, Debug)]
pub struct PrimedTntEntity {
    pub base: EntityBase,
    pub fuse: i32,
    /// `PrimedTntEntity.igniter` (the player who lit it with flint and steel): the explosion's credit.
    pub igniter: Option<u64>,
    /// The entity's own `Random` (`Entity.random`: the fizz of a burning TNT put out by water draws from it).
    pub random: mc_jvm::JavaRandom,
}

impl PrimedTntEntity {
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.98, 0.98);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        base.velocity_y = 0.2f32 as f64;
        Self { base, fuse: 80, igniter: None, random: mc_jvm::JavaRandom::new(0) }
    }
}

/// `FireworksEntity` (a firework rocket): 0.25 x 0.25, rises with growing speed for `max_age` ticks, then ends in the
/// explosion (entity event 17, which only the client turns into particles). Synced data 8 is its item (the stack that
/// made it: shared with the dispenser's slot in vanilla, see `World::dispense_firework`).
#[derive(Clone, Debug)]
pub struct FireworkEntity {
    pub base: EntityBase,
    pub age: i32,
    pub max_age: i32,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub in_water: bool,
    /// Synced data 8 (`item`): None until set (a rocket made without a tag).
    pub item: Option<crate::item::ItemStack>,
    /// How many times the item was set (each `syncedData.update` dirties the entry).
    pub item_version: u32,
    pub random: mc_jvm::JavaRandom,
}

impl FireworkEntity {
    /// `new FireworksEntity(world)`: only the size.
    pub fn bare(seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        Self { base, age: 0, max_age: 0, pitch: 0.0, last_yaw: 0.0, last_pitch: 0.0, in_water: false, item: None, item_version: 0, random: mc_jvm::JavaRandom::new(seed) }
    }

    /// `new FireworksEntity(world, x, y, z, item)`: the stack is kept when it has a tag (its `Flight` byte lengthens the
    /// flight); a gaussian each for the x and z velocity, 0.05 up, then the lifetime `10 * flight + nextInt(6) + nextInt(7)`.
    pub fn new(x: f64, y: f64, z: f64, item: Option<&crate::item::ItemStack>, seed: i64) -> Self {
        let mut e = Self::bare(seed);
        e.base.set_position(x, y, z);
        e.base.eye_height = 0.0;
        let mut flight = 1;
        if let Some(it) = item {
            if let Some(tag) = &it.nbt {
                e.item = Some(it.clone());
                e.item_version = 1;
                if let Some(crate::nbt::Nbt::Compound(fw)) = tag.get("Fireworks") {
                    if let Some(crate::nbt::Nbt::Byte(b)) = fw.get("Flight") {
                        flight += *b as i32;
                    }
                }
            }
        }
        e.base.velocity_x = e.random.next_gaussian() * 0.001;
        e.base.velocity_z = e.random.next_gaussian() * 0.001;
        e.base.velocity_y = 0.05;
        e.max_age = 10 * flight + e.random.next_int_bounded(6) + e.random.next_int_bounded(7);
        e
    }
}

/// `MinecartEntity` (`RideableMinecartEntity` variant 0, `ChestMinecartEntity` variant 1): 0.98 x 0.7, eye height half of
/// it, rides rails. Synced data 17 (damaged timer), 18 (swing direction, 1), 19 (damage); 20 - 22 (the custom display
/// block) are not ported. Its own Random takes the next entity seed.
#[derive(Clone, Debug)]
pub struct MinecartEntity {
    pub base: EntityBase,
    pub variant: i32,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
    pub flipped: bool,
    pub damaged_timer: i32,
    pub swing_direction: i32,
    pub damage: f32,
    /// The synced entries (bit 0: 17, bit 1: 18, bit 2: 19) an `update` changed since the tracker last looked, even when the value is
    /// back where it was (the timer counted down and was set to 10 again in one tick): the data watcher's entry is dirty then.
    pub synced_touched: u8,
    pub custom_name: Option<String>,
    /// A chest cart's 27 slots, a hopper cart's 5 (`InventoryMinecartEntity`).
    pub items: Vec<Option<crate::item::ItemStack>>,
    pub random: mc_jvm::JavaRandom,
    /// `FurnaceMinecartEntity.fuel`, `pushX`, `pushZ`, and the lit flag (synced data 16, bit 0).
    pub fuel: i32,
    pub push_x: f64,
    pub push_z: f64,
    pub lit: bool,
    /// `TntMinecartEntity.fuseTicks` (-1: not primed).
    pub fuse_ticks: i32,
    /// `HopperMinecartEntity.enabled` and `transferCooldown`.
    pub hopper_enabled: bool,
    pub transfer_cooldown: i32,
    /// The custom display block: synced data 22 (`hasCustomDisplayBlock`), 20 (`block & 65535 | metadata << 16`) and 21 (the offset).
    pub custom_display: bool,
    pub display_data: i32,
    pub display_offset: i32,
    /// `SpawnerMinecartEntity.spawner` (variant 4 only): the cart's own `MobSpawner`, its defaults until read.
    pub spawner: Option<crate::block_entity::MobSpawner>,
}

impl MinecartEntity {
    /// `getDisplayBlock()`: the block id (None: nothing is drawn in the cart). A custom block is `data 20 & 65535`, when that is
    /// above 0 and a block; otherwise `getDefaultDisplayBlock()` of the cart's class (chest 54, furnace cart the LIT furnace 62
    /// whether or not it is fuelled, TNT 46, spawner 52, hopper 154, none for the rideable cart).
    pub fn display_block(&self) -> Option<i32> {
        if self.custom_display {
            let id = self.display_data & 65535;
            return (id > 0 && id < 4096 && crate::block::registered(id).is_some()).then_some(id);
        }
        match self.variant {
            1 => Some(54),
            2 => Some(62),
            3 => Some(46),
            4 => Some(52),
            5 => Some(154),
            _ => None,
        }
    }

    /// `getDisplayBlockMetadata()`: `data 20 >> 16`, by default 2 for the furnace cart and 0 otherwise.
    pub fn display_block_meta(&self) -> i32 {
        if self.custom_display {
            self.display_data >> 16
        } else if self.variant == 2 {
            2
        } else {
            0
        }
    }

    /// `getDisplayBlockOffset()`: data 21, by default 8 for the chest cart, 1 for the hopper cart and 6 otherwise.
    pub fn display_block_offset(&self) -> i32 {
        if self.custom_display {
            self.display_offset
        } else {
            match self.variant {
                1 => 8,
                5 => 1,
                _ => 6,
            }
        }
    }

    /// `new MinecartEntity(world)` (the constructor `readNbt` uses): 0.98 x 0.7, eye height 0.35, at the origin.
    pub fn bare(variant: i32, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.blocks_building = true;
        base.set_size(0.98, 0.7);
        base.eye_height = base.height / 2.0;
        Self {
            base,
            variant,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            last_z: 0.0,
            flipped: false,
            damaged_timer: 0,
            swing_direction: 1,
            damage: 0.0,
            synced_touched: 0,
            custom_name: None,
            items: match variant {
                1 => vec![None; 27],
                5 => vec![None; 5],
                _ => Vec::new(),
            },
            random: mc_jvm::JavaRandom::new(seed),
            fuel: 0,
            push_x: 0.0,
            push_z: 0.0,
            lit: false,
            fuse_ticks: -1,
            hopper_enabled: true,
            transfer_cooldown: -1,
            custom_display: false,
            display_data: 0,
            display_offset: 6,
            spawner: (variant == 4).then(crate::block_entity::MobSpawner::default),
        }
    }

    /// `new MinecartEntity(world, x, y, z)`: the position, no velocity, `lastX` .. there.
    pub fn new(variant: i32, x: f64, y: f64, z: f64, seed: i64) -> Self {
        let mut m = Self::bare(variant, seed);
        m.base.set_position(x, y, z);
        m.base.velocity_x = 0.0;
        m.base.velocity_y = 0.0;
        m.base.velocity_z = 0.0;
        m.last_x = x;
        m.last_y = y;
        m.last_z = z;
        m
    }
}

/// `BoatEntity`: 1.5 x 0.6, eye height 0.3. Synced data 17 (damaged timer), 18 (swing direction, 1), 19 (damage).
#[derive(Clone, Debug)]
pub struct BoatEntity {
    pub base: EntityBase,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
    pub speed_boost: f64,
    /// The speed (`var23`) the tick had before `Entity.move`, for the rest of the tick of an old boat in the destination of an end portal.
    pub pre_move_speed: f64,
    /// `inWater` (`Entity.checkWaterCollisions`).
    pub in_water: bool,
    pub damaged_timer: i32,
    pub swing_direction: i32,
    pub damage: f32,
    /// As `MinecartEntity::synced_touched`.
    pub synced_touched: u8,
    pub random: mc_jvm::JavaRandom,
    /// `BoatEntity.empty` (a client's flag: no player rides it; `handleAttachEntity` sets it).
    pub empty: bool,
    /// The client's interpolation towards the last position packet (`lerpSteps`, `lerpX` ..., `lerpVelocityX` ...).
    pub lerp_steps: i32,
    pub lerp: (f64, f64, f64, f64, f64),
    pub lerp_velocity: (f64, f64, f64),
    /// `bp_leads`: a lead on the boat (modern boats can be leashed). Same meaning as the fields of [`LivingBase`] of the same names; `leashed` with
    /// no holder is a boat that waits for its `Leash` tag to be resolved. Never set while the switch is off.
    pub leashed: bool,
    pub leash_holder: Option<u64>,
    pub leash_holder_nid: i32,
    pub leash_tag: Option<LeashTag>,
    pub leash_nbt: Option<crate::nbt::NbtCompound>,
    /// `bp_boats` (modern boats; unused with the switch off): the turning rate (`deltaRotation`, degrees a tick).
    pub bp_delta_rotation: f32,
    /// Where it floated this tick and the tick before (`status`, `oldStatus`), the surface it floats on, the friction of what it rests on.
    pub bp_status: crate::bp_ext::boats::Status,
    pub bp_old_status: crate::bp_ext::boats::Status,
    pub bp_water_level: f64,
    pub bp_land_friction: f32,
    /// Server: ticks left of the driver's last `MCRS|Vehicle` move (the client drives the boat meanwhile) and the moves the driver may still send
    /// (a token bucket: `boats::MOVE_REFILL` a tick up to `boats::MOVE_CREDIT_CAP`, one per move).
    pub bp_drive: i32,
    pub bp_credit: u8,
    /// Client: the local player drives this boat; its keys (sideways, forward) as the input fields give them; the yaw the last tick turned it by
    /// (what the driver's view follows).
    pub bp_local: bool,
    /// Client: the world runs modern boats (so a boat nobody local drives eases to the server's packets, ridden or not).
    pub bp_modern: bool,
    pub bp_keys: (f32, f32),
    pub bp_turned: f32,
}

impl BoatEntity {
    /// `new BoatEntity(world)`.
    pub fn bare(seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.blocks_building = true;
        base.set_size(1.5, 0.6);
        base.eye_height = base.height / 2.0;
        Self {
            base,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            last_z: 0.0,
            speed_boost: 0.07,
            pre_move_speed: 0.0,
            in_water: false,
            damaged_timer: 0,
            swing_direction: 1,
            damage: 0.0,
            synced_touched: 0,
            random: mc_jvm::JavaRandom::new(seed),
            empty: true,
            lerp_steps: 0,
            lerp: (0.0, 0.0, 0.0, 0.0, 0.0),
            lerp_velocity: (0.0, 0.0, 0.0),
            leashed: false,
            leash_holder: None,
            leash_holder_nid: -1,
            leash_tag: None,
            leash_nbt: None,
            bp_delta_rotation: 0.0,
            bp_status: crate::bp_ext::boats::Status::InAir,
            bp_old_status: crate::bp_ext::boats::Status::InAir,
            bp_water_level: 0.0,
            bp_land_friction: 0.0,
            bp_drive: 0,
            bp_credit: crate::bp_ext::boats::MOVE_CREDIT_CAP,
            bp_local: false,
            bp_modern: false,
            bp_keys: (0.0, 0.0),
            bp_turned: 0.0,
        }
    }

    /// `new BoatEntity(world, x, y, z)`: set at `y + eyeHeight`.
    pub fn new(x: f64, y: f64, z: f64, seed: i64) -> Self {
        let mut b = Self::bare(seed);
        let eh = b.base.eye_height as f64;
        b.base.set_position(x, y + eh, z);
        b.base.velocity_x = 0.0;
        b.base.velocity_y = 0.0;
        b.base.velocity_z = 0.0;
        b.last_x = x;
        b.last_y = y;
        b.last_z = z;
        b
    }
}

/// `PaintingEntity.Motive`: name, width, height (in sixteenths of a block), texture u and v.
pub const MOTIVES: [(&str, i32, i32, i32, i32); 26] = [
    ("Kebab", 16, 16, 0, 0),
    ("Aztec", 16, 16, 16, 0),
    ("Alban", 16, 16, 32, 0),
    ("Aztec2", 16, 16, 48, 0),
    ("Bomb", 16, 16, 64, 0),
    ("Plant", 16, 16, 80, 0),
    ("Wasteland", 16, 16, 96, 0),
    ("Pool", 32, 16, 0, 32),
    ("Courbet", 32, 16, 32, 32),
    ("Sea", 32, 16, 64, 32),
    ("Sunset", 32, 16, 96, 32),
    ("Creebet", 32, 16, 128, 32),
    ("Wanderer", 16, 32, 0, 64),
    ("Graham", 16, 32, 16, 64),
    ("Match", 32, 32, 0, 128),
    ("Bust", 32, 32, 32, 128),
    ("Stage", 32, 32, 64, 128),
    ("Void", 32, 32, 96, 128),
    ("SkullAndRoses", 32, 32, 128, 128),
    ("Wither", 32, 32, 160, 128),
    ("Fighters", 64, 32, 0, 96),
    ("Pointer", 64, 64, 0, 192),
    ("Pigscene", 64, 64, 64, 192),
    ("BurningSkull", 64, 64, 128, 192),
    ("Skeleton", 64, 48, 192, 64),
    ("DonkeyKong", 64, 48, 192, 112),
];

/// What `MobEntity.writeCustomNbt` keeps of the entity a mob is leashed to: a living holder's UUID, or the block of a
/// knot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LeashTag {
    Living(i64, i64),
    Knot(i32, i32, i32),
}

/// What a `DecorationEntity` is.
#[derive(Clone, Debug)]
pub enum HangingKind {
    /// `LeadKnotEntity` (9 x 9 sixteenths; never saved, tied to a fence).
    LeashKnot,
    /// `PaintingEntity`: the motive (an index into [`MOTIVES`]; None until the constructor or `readCustomNbt` chose one).
    Painting { motive: Option<usize> },
    /// CUSTOM-ART (not vanilla): a Custom Painting - a painting of exactly its art's size in blocks (`w * 16` x `h * 16` sixteenths), whose front shows the
    /// picture the hash names. Saved as a `Painting` with a `CustomArt` compound instead of a `Motive`; placed, dropped and synced by the Custom Painting item.
    CustomPainting { art: crate::custom_art::tag::PaintingTag },
    /// `ItemFrameEntity`: the displayed item (synced data 2), its rotation (synced data 3), `setDropChance`, and a counter
    /// of the `setDisplayItem` calls (each one marks the synced entry dirty, whatever it holds).
    ItemFrame { item: Option<crate::item::ItemStack>, rotation: i32, drop_chance: f32, item_version: u32 },
}

/// `DecorationEntity` (`PaintingEntity`, `ItemFrameEntity`): hangs on the face of a wall block.
#[derive(Clone, Debug)]
pub struct HangingEntity {
    pub base: EntityBase,
    pub kind: HangingKind,
    pub ticks_since_validation: i32,
    pub dir: i32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub last_yaw: f32,
    pub random: mc_jvm::JavaRandom,
}

impl HangingEntity {
    /// `new PaintingEntity(world)` / `new ItemFrameEntity(world)`: 0.5 x 0.5, eye height 0.
    pub fn bare(painting: bool, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.eye_height = 0.0;
        base.set_size(0.5, 0.5);
        Self {
            base,
            kind: if painting {
                HangingKind::Painting { motive: None }
            } else {
                HangingKind::ItemFrame { item: None, rotation: 0, drop_chance: 1.0, item_version: 0 }
            },
            ticks_since_validation: 0,
            dir: 0,
            block_x: 0,
            block_y: 0,
            block_z: 0,
            last_yaw: 0.0,
            random: mc_jvm::JavaRandom::new(seed),
        }
    }

    /// `getWidth()` in sixteenths of a block.
    pub fn width_px(&self) -> i32 {
        match &self.kind {
            HangingKind::Painting { motive } => MOTIVES[motive.expect("NullPointerException: no motive")].1,
            HangingKind::CustomPainting { art } => art.w * 16,
            HangingKind::ItemFrame { .. } | HangingKind::LeashKnot => 9,
        }
    }

    pub fn height_px(&self) -> i32 {
        match &self.kind {
            HangingKind::Painting { motive } => MOTIVES[motive.expect("NullPointerException: no motive")].2,
            HangingKind::CustomPainting { art } => art.h * 16,
            HangingKind::ItemFrame { .. } | HangingKind::LeashKnot => 9,
        }
    }

    /// `new LeadKnotEntity(world, x, y, z)`: the constructor of `DecorationEntity` (0.5 x 0.5, eye height 0, the block),
    /// then `setPosition(x + 0.5, y + 0.5, z + 0.5)`; `setDirection` does nothing for a knot.
    pub fn leash_knot(x: i32, y: i32, z: i32, seed: i64) -> Self {
        let mut h = Self::bare(false, seed);
        h.kind = HangingKind::LeashKnot;
        h.block_x = x;
        h.block_y = y;
        h.block_z = z;
        h.base.set_position(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
        h
    }

    /// `getPositionOffset(length)`.
    fn position_offset(length: i32) -> f32 {
        if length == 32 || length == 64 {
            0.5
        } else {
            0.0
        }
    }

    /// `DecorationEntity.setDirection(dir)`: the yaw, the position against the wall and the thin box.
    pub fn set_direction(&mut self, dir: i32) {
        self.dir = dir;
        self.base.yaw = (dir * 90) as f32;
        self.last_yaw = self.base.yaw;
        let (w, h) = (self.width_px(), self.height_px());
        let mut var2 = w as f32;
        let var3 = h as f32;
        let mut var4 = w as f32;
        if dir != 2 && dir != 0 {
            var2 = 0.5;
        } else {
            var4 = 0.5;
            self.base.yaw = (([2, 3, 0, 1][dir as usize]) * 90) as f32;
            self.last_yaw = self.base.yaw;
        }
        let var10 = var2 / 32.0f32;
        let var11 = var3 / 32.0f32;
        let var12 = var4 / 32.0f32;
        let mut var5 = self.block_x as f32 + 0.5f32;
        let mut var6 = self.block_y as f32 + 0.5f32;
        let mut var7 = self.block_z as f32 + 0.5f32;
        let var8 = 0.5625f32;
        if dir == 2 {
            var7 -= var8;
        }
        if dir == 1 {
            var5 -= var8;
        }
        if dir == 0 {
            var7 += var8;
        }
        if dir == 3 {
            var5 += var8;
        }
        if dir == 2 {
            var5 -= Self::position_offset(w);
        }
        if dir == 1 {
            var7 += Self::position_offset(w);
        }
        if dir == 0 {
            var5 += Self::position_offset(w);
        }
        if dir == 3 {
            var7 -= Self::position_offset(w);
        }
        var6 += Self::position_offset(h);
        self.base.set_position(var5 as f64, var6 as f64, var7 as f64);
        let var9 = -0.03125f32;
        self.base.shape = Aabb::new(
            (var5 - var10 - var9) as f64,
            (var6 - var11 - var9) as f64,
            (var7 - var12 - var9) as f64,
            (var5 + var10 + var9) as f64,
            (var6 + var11 + var9) as f64,
            (var7 + var12 + var9) as f64,
        );
    }

    /// `ItemFrameEntity.setDisplayItem(item)`: a copy of size 1.
    pub fn set_display_item(&mut self, item: &crate::item::ItemStack) {
        if let HangingKind::ItemFrame { item: slot, item_version, .. } = &mut self.kind {
            let mut c = item.copy();
            c.size = 1;
            *slot = Some(c);
            *item_version += 1;
        }
    }
}

/// The entities the port ticks.
///
/// Each variant is a vanilla class or a family of them: the path-finding mobs share [`PathMob`], told apart by
/// [`MobKind`], and `Thrown` / `Fireball` cover several projectile classes. The world ticks a clone and stores it back,
/// so a variant's state must be `Clone`; a mod entity (planned) follows the same rule.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum Entity {
    FallingBlock(FallingBlockEntity),
    Item(ItemEntity),
    PrimedTnt(PrimedTntEntity),
    /// `FireworksEntity`: a firework rocket.
    Firework(FireworkEntity),
    Thrown(ThrownEntity),
    /// `FishingBobberEntity` (a fishing rod's cast).
    Bobber(BobberEntity),
    Arrow(ArrowEntity),
    /// `FireballEntity` / `SmallFireballEntity` (`ProjectileEntity`): a ghast's or a blaze's fireball.
    Fireball(FireballEntity),
    XpOrb(XpOrbEntity),
    Bat(BatEntity),
    PathMob(Box<PathMob>),
    Player(Box<PlayerEntity>),
    /// `EnderEyeEntity` (an eye of ender thrown towards the nearest stronghold).
    EnderEye(EnderEyeEntity),
    /// `EnderCrystalEntity` (D163).
    Crystal(CrystalEntity),
    Minecart(MinecartEntity),
    Boat(BoatEntity),
    Hanging(HangingEntity),
}

impl Clone for Entity {
    fn clone(&self) -> Self {
        match self {
            Entity::FallingBlock(x) => Entity::FallingBlock(x.clone()),
            Entity::Item(x) => Entity::Item(x.clone()),
            Entity::PrimedTnt(x) => Entity::PrimedTnt(x.clone()),
            Entity::Firework(x) => Entity::Firework(x.clone()),
            Entity::Thrown(x) => Entity::Thrown(x.clone()),
            Entity::Bobber(x) => Entity::Bobber(x.clone()),
            Entity::Arrow(x) => Entity::Arrow(x.clone()),
            Entity::Fireball(x) => Entity::Fireball(x.clone()),
            Entity::XpOrb(x) => Entity::XpOrb(x.clone()),
            Entity::Bat(x) => Entity::Bat(x.clone()),
            Entity::PathMob(x) => Entity::PathMob(x.clone()),
            Entity::Player(x) => Entity::Player(x.clone()),
            Entity::EnderEye(x) => Entity::EnderEye(x.clone()),
            Entity::Crystal(x) => Entity::Crystal(x.clone()),
            Entity::Minecart(x) => Entity::Minecart(x.clone()),
            Entity::Boat(x) => Entity::Boat(x.clone()),
            Entity::Hanging(x) => Entity::Hanging(x.clone()),
        }
    }

    /// The entity tick's scratch copy ([`World::tick_entity_with`]) is overwritten with the entity's state: a mob keeps the buffers it has
    /// (goal lists, modifiers, names) instead of allocating them again. Any other variant, or a different one, is a plain clone.
    fn clone_from(&mut self, source: &Self) {
        match (&mut *self, source) {
            (Entity::PathMob(a), Entity::PathMob(b)) => a.clone_from(b),
            _ => *self = source.clone(),
        }
    }
}

/// A goal of a mob's goal selector, with its own state.
#[derive(Clone, Debug)]
pub enum Goal {
    Swim,
    /// `EscapeDangerGoal(speed)`: a spot within 5 x 4 to run to when attacked or burning.
    EscapeDanger { speed: f64, target: (f64, f64, f64) },
    /// `PlayerControlGoal(mob, 0.3F)`: the speed it has built up, the carrot's boost (`moving`, its tick and length).
    PlayerControl { speed: f32, moving: bool, moving_ticks: i32, max_moving_ticks: i32 },
    /// `AnimalBreedGoal(animal, speed)`: the mate (an entity id) and the breed timer.
    AnimalBreed { speed: f64, mate: Option<u64>, timer: i32 },
    /// `TemptGoal(mob, speed, item, false)`: the player it follows (an entity id), where that player was when it
    /// started, the navigation's float flag it put aside.
    /// With `scared` (`scaredByMovement`) it also gives up when the player moves or turns: `look` is the player's pitch and yaw.
    Tempt { delay: i32, speed: f64, item: i32, player: Option<u64>, target: (f64, f64, f64), active: bool, in_water: bool, scared: bool, look: (f64, f64) },
    /// `FollowParentGoal(child, speed)`: the parent (an entity id) and the path delay.
    FollowParent { speed: f64, parent: Option<u64>, delay: i32 },
    WanderAround { speed: f64, target: (f64, f64, f64) },
    /// `LookAtEntityGoal(mob, PlayerEntity.class, range)` (chance 0.02): the player looked at (an entity id).
    LookAtPlayer { range: f32, target: Option<u64>, look_time: i32 },
    LookAround { dx: f64, dz: f64, time: i32 },
    EatGrass { timer: i32 },
    /// `BreakDoorGoal(mob)` (`AbstractDoorInteractGoal`'s fields; `previousBreakProgress` starts at -1 and is not reset).
    BreakDoor { door: (i32, i32, i32), should_stop: bool, offset_x: f32, offset_z: f32, break_progress: i32, previous_break_progress: i32 },
    /// `MeleeAttackGoal(mob, targetType, speed, pauseWhenMobIdle)`: the target class it accepts (None: any), the
    /// attack cooldown (not reset by start / stop), the path-update countdown and the path found by `canStart`.
    MeleeAttack { target_type: Option<TargetKind>, speed: f64, pause_when_idle: bool, attack_cooldown: i32, update_countdown: i32, path: Option<crate::world::ai::Path> },
    /// `ProjectileAttackGoal(mob, speed, minCooldown, maxCooldown, attackRange)`: the target it took in `canStart`
    /// (kept while the navigation runs on, even once the mob's attack target is gone), `ticksUntilNextAttack` (-1
    /// between runs) and `seenTargetTicks`.
    ProjectileAttack { target: Option<u64>, ticks_until_next_attack: i32, speed: f64, seen_target_ticks: i32, min_cooldown: i32, max_cooldown: i32, attack_range: f32 },
    /// `WanderThroughVillageAtNightGoal(entity, speed, friendly)`: the path and the door it heads for, the doors visited
    /// (arena indices).
    WanderThroughVillageAtNight { speed: f64, friendly: bool, path: Option<crate::world::ai::Path>, next_door: Option<usize>, visited: Vec<usize> },
    AvoidSunlight,
    EscapeSunlight { target: (f64, f64, f64) },
    /// `CreeperIgniteGoal`: the target it took in `start`.
    CreeperIgnite { target: Option<u64> },
    /// `OcelotSitOnBlockGoal(ocelot, speed)`: the timers, the stay time, the block it sits on.
    OcelotSitOnBlock { speed: f64, timer: i32, sitting_timer: i32, max_stay_time: i32, target: (i32, i32, i32) },
    /// `AttackGoal(mob)` (an ocelot's): the attack target taken in `canStart`, the attack cooldown.
    CatAttack { target: Option<u64>, cooldown: i32 },
    /// `HorseBondWithPlayerGoal` (only starts with a rider): the spot it runs to.
    HorseBond { target: (f64, f64, f64) },
    /// `SitGoal` (controls 5).
    Sit,
    /// `PounceAtTargetGoal(mob, speed)`: the target it took in `canStart`.
    Pounce { speed: f32, target: Option<u64> },
    /// `FollowOwnerGoal(pet, speed, minDistance, maxDistance)`: the owner, the path timer, the navigation's float flag.
    FollowOwner { speed: f64, min_distance: f32, max_distance: f32, owner: Option<u64>, update_timer: i32, in_water: bool },
    /// `WolfBegGoal(wolf, distance)`: the player and the timer.
    WolfBeg { distance: f32, player: Option<u64>, timer: i32 },
    /// `FleeEntityGoal(mob, class, range, slow, fast)` (a villager's from zombies, a creeper's from ocelots, an ocelot's from players):
    /// the entity run from and the path `canStart` found.
    FleeZombie { class: FleeClass, range: f32, slow: f64, fast: f64, target: Option<u64>, path: Option<crate::world::ai::Path> },
    /// `StopFollowingCustomerGoal` (the trade goal; controls 5).
    StopFollowingCustomer,
    /// `StayIndoorsGoal`: the door it took and the spot it last left (`x`, `y` is the z).
    StayIndoors { door: Option<usize>, x: i32, y: i32 },
    /// `RestrictOpenDoorGoal`.
    RestrictOpenDoor { door: Option<usize> },
    /// `LongDoorInteractGoal(mob, shouldCloseDoor)` (`AbstractDoorInteractGoal`'s fields; start never calls the super's).
    LongDoorInteract { should_close: bool, ticks_left: i32, door: (i32, i32, i32), should_stop: bool, offset_x: f32, offset_z: f32 },
    /// `WanderThroughVillageGoal(entity, speed)` (towards the village restriction).
    WanderThroughVillage { speed: f64, target: (f64, f64, f64) },
    /// `VillagerMatingGoal`.
    VillagerMating { mate: Option<u64>, village: Option<usize>, breed_timer: i32 },
    /// `FollowGolemGoal(villager)`: the golem that holds out its rose (an entity id), the tick of its look timer at which the
    /// villager sets off, whether it follows.
    FollowGolem { golem: Option<u64>, golem_looking_ticks: i32, following: bool },
    /// `GoToEntityTargetGoal(golem, speed, maxDistance)` (`MoveTowardsTarget`): the attack target and the spot found.
    MoveTowardsTarget { speed: f64, max_distance: f32, target: Option<u64>, pos: (f64, f64, f64) },
    /// `IronGolemLookGoal`: the villager and the countdown.
    IronGolemLook { villager: Option<u64>, countdown: i32 },
    /// `FormCaravanGoal(villager, speed)`.
    FormCaravan { speed: f64, target: Option<u64>, countdown: i32 },
    /// VOX (the villager overhaul): the day's schedule goal (work, gather, meal, sleep; `world/vox/schedule.rs`): the phase, the block it is about, the cell
    /// it walks to, the path timer, the crop a farmer goes to, the ticks it has run.
    VoxSchedule { phase: u8, target: (i32, i32, i32), goto: (i32, i32, i32), repath: i32, crop: Option<(i32, i32, i32)>, task: i32 },
    /// `LookAtEntityGoal` / `GoToEntityGoal` (controls 3) / `LookAtCustomerGoal`: the class looked for, the range, the chance,
    /// the entity looked at and the look timer.
    LookAtEntity { class: LookClass, range: f32, chance: f32, controls: i32, target: Option<u64>, look_time: i32 },
}

/// What a `FleeEntityGoal` runs from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FleeClass {
    /// `ZombieEntity.class` (a zombie pigman is one too).
    Zombie,
    /// `OcelotEntity.class`.
    Ocelot,
    /// `PlayerEntity.class`.
    Player,
}

/// The class a `LookAtEntityGoal` looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LookClass {
    Player,
    Villager,
    /// `MobEntity`.
    Mob,
    /// The villager's customer (`LookAtCustomerGoal`).
    Customer,
    /// `IronGolemEntity`.
    IronGolem,
}

impl Goal {
    /// The villager's own goals (their logic is in `world/villagers.rs`).
    pub fn is_villager(&self) -> bool {
        matches!(
            self,
            Goal::FleeZombie { .. }
                | Goal::StopFollowingCustomer
                | Goal::StayIndoors { .. }
                | Goal::RestrictOpenDoor { .. }
                | Goal::LongDoorInteract { .. }
                | Goal::WanderThroughVillage { .. }
                | Goal::WanderThroughVillageAtNight { .. }
                | Goal::VillagerMating { .. }
                | Goal::FollowGolem { .. }
                | Goal::MoveTowardsTarget { .. }
                | Goal::IronGolemLook { .. }
                | Goal::FormCaravan { .. }
                | Goal::VoxSchedule { .. }
                | Goal::LookAtEntity { .. }
        )
    }

    /// `getControls()`.
    pub fn controls(&self) -> i32 {
        match self {
            Goal::Swim => 4,
            Goal::EscapeDanger { .. }
            | Goal::WanderAround { .. }
            | Goal::WanderThroughVillageAtNight { .. }
            | Goal::EscapeSunlight { .. }
            | Goal::CreeperIgnite { .. }
            => 1,
            Goal::Sit | Goal::Pounce { .. } | Goal::OcelotSitOnBlock { .. } => 5,
            Goal::HorseBond { .. } => 1,
            Goal::WolfBeg { .. } => 2,
            Goal::FollowOwner { .. } => 3,
            Goal::PlayerControl { .. } | Goal::EatGrass { .. } => 7,
            Goal::AnimalBreed { .. } | Goal::Tempt { .. } | Goal::LookAround { .. } | Goal::MeleeAttack { .. } | Goal::ProjectileAttack { .. } | Goal::CatAttack { .. } => 3,
            Goal::FollowParent { .. } | Goal::BreakDoor { .. } | Goal::AvoidSunlight => 0,
            Goal::LookAtPlayer { .. } => 2,
            Goal::FleeZombie { .. } | Goal::StayIndoors { .. } | Goal::WanderThroughVillage { .. } | Goal::FormCaravan { .. } => 1,
            Goal::StopFollowingCustomer => 5,
            Goal::RestrictOpenDoor { .. } | Goal::LongDoorInteract { .. } => 0,
            Goal::VillagerMating { .. } | Goal::FollowGolem { .. } | Goal::IronGolemLook { .. } => 3,
            Goal::MoveTowardsTarget { .. } => 1,
            Goal::VoxSchedule { .. } => 3,
            Goal::LookAtEntity { controls, .. } => *controls,
        }
    }
}

/// The class a target goal / melee goal accepts: players, or villagers (none exist in the port).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetKind {
    Player,
    Villager,
    Sheep,
    Chicken,
    /// `MobEntity` filtered by `Monster.FILTER` (a golem's).
    Monster,
}

/// A goal of the target selector (`targetSelector`; all have control bits 1): `TrackTargetGoal`'s state
/// (`checkVisibility`, `timeWithoutVisibility`; `checkCanNavigate` is false for every goal ported) with the goal's own.
#[derive(Clone, Debug)]
pub enum TargetGoal {
    /// `RevengeGoal(mob, callOthersForRevenge)`: `lastAttackedTime` (0).
    Revenge { call_others: bool, last_attacked_time: i32, time_without_visibility: i32 },
    /// `ActiveTargetGoal(mob, class, chance, checkVisibility)`: the remembered candidate.
    ActiveTarget { kind: TargetKind, chance: i32, check_visibility: bool, target: Option<u64>, time_without_visibility: i32 },
    /// `UntamedActiveTargetGoal`: an `ActiveTargetGoal` that only runs while the pet is untamed.
    UntamedActiveTarget { kind: TargetKind, chance: i32, check_visibility: bool, target: Option<u64>, time_without_visibility: i32 },
    /// `AttackWithOwnerGoal`: the owner's attacker; `lasAttackTime`.
    AttackWithOwner { last_time: i32, target: Option<u64>, time_without_visibility: i32 },
    /// `OwnerHurtGoal`: what the owner attacked last; `ownerLastAttackedTime`.
    OwnerHurt { last_time: i32, target: Option<u64>, time_without_visibility: i32 },
    /// `ActiveTargetGoal<MobEntity>(mob, MobEntity.class, 0, checkVisibility, checkCanNavigate, Monster.FILTER)` (a golem's) with
    /// `TrackTargetGoal`'s `canNavigateFlag` / `checkCanNavigateCooldown`.
    ActiveMonster { check_visibility: bool, check_can_navigate: bool, target: Option<u64>, time_without_visibility: i32, nav_flag: i32, nav_cooldown: i32 },
    /// `ActiveTargetGoal<MobEntity>(wither, MobEntity.class, 0, false, false, UNDEAD_FILTER)`: any mob but an undead one.
    ActiveNonUndead { target: Option<u64>, time_without_visibility: i32 },
    /// `TrackIronGolemTargetGoal` (`checkCanNavigate` true).
    TrackIronGolem { target: Option<u64>, time_without_visibility: i32, nav_flag: i32, nav_cooldown: i32 },
}

/// A heavy field of a mob (its goals, navigation, attribute modifiers) as the entity tick hands it over (SP15): the tick works on a
/// copy of the entity (`World::tick_entity_with`) while the map keeps the state the tick began with, which other entities' queries
/// read. Cloning the heavy fields every tick was a third of the cost of that copy, and nothing reads them through the map slot of
/// the entity being ticked, so the working copy takes the real value (an exchange) and the slot keeps a hollow husk until the
/// tick puts the working copy back. Reading a hollow field is a bug in the port (it would have been the pre-tick value): it panics.
pub struct Held<T> {
    v: T,
    hollow: bool,
}

impl<T> Held<T> {
    pub const fn new(v: T) -> Self {
        Self { v, hollow: false }
    }

    /// `self` takes the value of `src`; `src` keeps `self`'s old one as a hollow husk (never read).
    pub fn exchange(&mut self, src: &mut Held<T>) {
        assert!(!src.hollow, "SP15: the heavy part of an entity that is being ticked was handed over twice");
        std::mem::swap(&mut self.v, &mut src.v);
        self.hollow = false;
        src.hollow = true;
    }

    #[cold]
    #[inline(never)]
    fn read_hollow() -> ! {
        panic!("SP15: a heavy part (goals, navigation, attribute modifiers) of the entity being ticked was read through the entity map")
    }
}

impl<T> std::ops::Deref for Held<T> {
    type Target = T;
    #[inline]
    fn deref(&self) -> &T {
        if self.hollow {
            Self::read_hollow();
        }
        &self.v
    }
}

impl<T> std::ops::DerefMut for Held<T> {
    #[inline]
    fn deref_mut(&mut self) -> &mut T {
        if self.hollow {
            Self::read_hollow();
        }
        &mut self.v
    }
}

impl<T: Clone> Clone for Held<T> {
    fn clone(&self) -> Self {
        if self.hollow {
            Self::read_hollow();
        }
        Self { v: self.v.clone(), hollow: false }
    }

    fn clone_from(&mut self, source: &Self) {
        if source.hollow {
            Self::read_hollow();
        }
        self.hollow = false;
        self.v.clone_from(&source.v);
    }
}

impl<T: std::fmt::Debug> std::fmt::Debug for Held<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.hollow {
            f.write_str("Held(hollow)")
        } else {
            self.v.fmt(f)
        }
    }
}

impl<T: Default> Default for Held<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T> From<T> for Held<T> {
    fn from(v: T) -> Self {
        Self::new(v)
    }
}

/// The target selector: the same `GoalSelector.tick` logic over [`TargetGoal`]s.
#[derive(Debug, Default)]
pub struct TargetSelector {
    pub goals: Vec<(i32, TargetGoal)>,
    pub active: Vec<usize>,
    pub ticks: i32,
}

impl Clone for TargetSelector {
    fn clone(&self) -> Self {
        Self { goals: self.goals.clone(), active: self.active.clone(), ticks: self.ticks }
    }

    fn clone_from(&mut self, source: &Self) {
        let TargetSelector { goals: _, active: _, ticks: _ } = source;
        self.goals.clone_from(&source.goals);
        self.active.clone_from(&source.active);
        self.ticks = source.ticks;
    }
}

/// `GoalSelector`: (priority, goal) in insertion order, the active goals (indices, in activation order), the tick
/// counter.
#[derive(Debug, Default)]
pub struct GoalSelector {
    pub goals: Vec<(i32, Goal)>,
    pub active: Vec<usize>,
    pub ticks: i32,
}

impl Clone for GoalSelector {
    fn clone(&self) -> Self {
        Self { goals: self.goals.clone(), active: self.active.clone(), ticks: self.ticks }
    }

    fn clone_from(&mut self, source: &Self) {
        let GoalSelector { goals: _, active: _, ticks: _ } = source;
        self.goals.clone_from(&source.goals);
        self.active.clone_from(&source.active);
        self.ticks = source.ticks;
    }
}

/// The animals ported so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MobKind {
    Chicken,
    Pig,
    Cow,
    Sheep,
    Zombie,
    Skeleton,
    Creeper,
    Spider,
    Squid,
    Slime,
    /// `MagmaCubeEntity` (62): a slime that is immune to fire, jumps higher and splits into magma cubes.
    MagmaCube,
    Enderman,
    /// `MooshroomEntity` (entity id 96): a cow that can be sheared.
    MushroomCow,
    /// `WolfEntity` (95).
    Wolf,
    /// `EntityHorse` (100; `HorseBaseEntity` in these mappings).
    Horse,
    /// `VillagerEntity` (120).
    Villager,
    /// `IronGolemEntity` (99).
    IronGolem,
    /// `SnowGolemEntity` (97).
    SnowGolem,
    /// `ZombiePigmanEntity` (57): a zombie with the old AI, neutral until it is hit.
    ZombiePigman,
    /// `GhastEntity` (56): a `FlyingMobEntity` 4 x 4 that shoots fireballs.
    Ghast,
    /// `BlazeEntity` (61): a `MonsterEntity` with the old AI that hovers and shoots small fireballs.
    Blaze,
    /// `EnderDragonEntity` (63): a 16 x 8 `MobEntity` with seven hit boxes ([`DragonState`]).
    EnderDragon,
    /// `WitchEntity` (66): a goal-AI monster that throws potions.
    Witch,
    /// `OcelotEntity` (98): a tameable cat.
    Ocelot,
    /// `SilverfishEntity` (60): an old-AI monster that hides in stone.
    Silverfish,
    /// `CaveSpiderEntity` (59): a small, poisonous spider.
    CaveSpider,
    /// `WitherEntity` (64): the boss, a 0.9 x 4 goal-AI monster with three heads ([`WitherState`]).
    Wither,
}

/// One `EnderDragonPart` of the dragon: its position (`setPositionAndAngles(x, y, z, 0, 0)`), its size and its box.
#[derive(Clone, Debug)]
pub struct DragonPart {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub width: f32,
    pub height: f32,
    pub shape: Aabb,
    /// `onFireTimer` (`Entity.setOnFireFor`): a part is a plain `Entity` the dragon ticks, so it burns and takes the fire damage
    /// every 20 ticks (which turns the dragon: `EnderDragonEntity.takeDamage(part, source, amount)`).
    pub fire: i32,
    /// `Entity.velocityX / Y / Z`: a part never moves, but the water's current pushes it (`checkWaterCollisions`), and its splash
    /// sound takes its volume from that.
    pub velocity: (f64, f64, f64),
    /// `Entity.inWater` and `firstTick` (true until the part's first `baseTick` ends).
    pub in_water: bool,
    pub first_tick: bool,
    /// The part's own `Random` (`Entity.<init>`: the seed the oracle's counter gave it, the dragon's plus one for the head, and so on).
    pub random: mc_jvm::JavaRandom,
}

impl DragonPart {
    /// `new EnderDragonPart(dragon, name, width, height)`: `setSize` on an entity at the origin (the box is not centred); `seed` is
    /// its Random's.
    pub fn new(width: f32, height: f32, seed: i64) -> Self {
        let mut b = EntityBase::new();
        b.set_size(width, height);
        Self { x: 0.0, y: 0.0, z: 0.0, width, height, shape: b.shape, fire: 0, velocity: (0.0, 0.0, 0.0), in_water: false, first_tick: true, random: mc_jvm::JavaRandom::new(seed) }
    }

    /// `setPositionAndAngles(x, y, z, 0, 0)` (an `Entity`'s eye height 0): the box around the position.
    pub fn place(&mut self, x: f64, y: f64, z: f64) {
        self.x = x;
        self.y = y;
        self.z = z;
        let half = self.width / 2.0;
        self.shape = Aabb::new(x - half as f64, y, z - half as f64, x + half as f64, y + self.height as f64, z + half as f64);
    }
}

/// The parts of the dragon in the order of its `parts` array: head, body, the three tail parts, the wings.
pub const DRAGON_HEAD: usize = 0;
pub const DRAGON_BODY: usize = 1;
pub const DRAGON_TAIL_BASE: usize = 2;
pub const DRAGON_TAIL_MIDDLE: usize = 3;
pub const DRAGON_TAIL_END: usize = 4;
pub const DRAGON_RIGHT_WING: usize = 5;
pub const DRAGON_LEFT_WING: usize = 6;

/// The dragon's own state (`EnderDragonEntity`): the point it flies to, the ring buffer of its last 64 (yaw, y, 0), the wing
/// position, the target flags, the player it follows, the death counter, the crystal that heals it, and its seven parts.
#[derive(Clone, Debug)]
pub struct DragonState {
    pub target_x: f64,
    pub target_y: f64,
    pub target_z: f64,
    pub segments: [[f64; 3]; 64],
    pub latest_segment: i32,
    pub parts: [DragonPart; 7],
    pub last_wing_position: f32,
    pub wing_position: f32,
    pub needs_new_target: bool,
    pub restrict_movement: bool,
    /// `target`: the entity id of the player it follows.
    pub target: Option<u64>,
    /// The `target` object's `x`, `z` and `shape.minY` when the dragon last read them: Java holds the object itself, whose
    /// fields outlive its leaving the world; the world's table of such objects is bounded, so this is the fallback.
    pub target_last: Option<(f64, f64, f64)>,
    pub ticks_since_death: i32,
    /// `connectedCrystal`: an entity id.
    pub connected_crystal: Option<u64>,
}

impl DragonState {
    /// `new EnderDragonEntity(world)`: the parts' sizes, `targetY = 100`.
    pub fn new() -> Self {
        Self::new_seeded(0)
    }

    /// [`DragonState::new`] for a dragon whose own Random has the seed `seed`: its seven parts are constructed right after it, so
    /// their Randoms have the next seven.
    pub fn new_seeded(seed: i64) -> Self {
        Self {
            target_x: 0.0,
            target_y: 100.0,
            target_z: 0.0,
            segments: [[0.0; 3]; 64],
            latest_segment: -1,
            parts: [
                DragonPart::new(6.0, 6.0, seed + 1),
                DragonPart::new(8.0, 8.0, seed + 2),
                DragonPart::new(4.0, 4.0, seed + 3),
                DragonPart::new(4.0, 4.0, seed + 4),
                DragonPart::new(4.0, 4.0, seed + 5),
                DragonPart::new(4.0, 4.0, seed + 6),
                DragonPart::new(4.0, 4.0, seed + 7),
            ],
            last_wing_position: 0.0,
            wing_position: 0.0,
            needs_new_target: false,
            restrict_movement: false,
            target: None,
            target_last: None,
            ticks_since_death: 0,
            connected_crystal: None,
        }
    }
}

impl Default for DragonState {
    fn default() -> Self {
        Self::new()
    }
}

/// A ghast's own state (`GhastEntity`): the cooldown of its path check, the point it floats to, its target (an entity
/// id), the target search timer, the fireball charge (`lastChargeTicks` / `chargeTicks`; synced data 16 is
/// `chargeTicks > 10`), the explosion power of its fireballs.
#[derive(Clone, Debug)]
pub struct GhastState {
    pub collision_check_cooldown: i32,
    pub float_target: (f64, f64, f64),
    pub target: Option<u64>,
    pub find_target_timer: i32,
    pub last_charge_ticks: i32,
    pub charge_ticks: i32,
    pub fireball_strength: i32,
    pub charging: i8,
}

impl Default for GhastState {
    fn default() -> Self {
        Self { collision_check_cooldown: 0, float_target: (0.0, 0.0, 0.0), target: None, find_target_timer: 0, last_charge_ticks: 0, charge_ticks: 0, fireball_strength: 1, charging: 0 }
    }
}

/// A blaze's own state (`BlazeEntity`): the hover height offset and its re-roll countdown, the fire cycle's step, and
/// synced data 16 bit 0 (`fire active`).
#[derive(Clone, Debug)]
pub struct BlazeState {
    pub eye_offset: f32,
    pub eye_offset_cooldown: i32,
    pub fire_activation: i32,
    pub fire_active: bool,
}

impl Default for BlazeState {
    fn default() -> Self {
        Self { eye_offset: 0.5, eye_offset_cooldown: 0, fire_activation: 0, fire_active: false }
    }
}

/// The wither's own state (`WitherEntity`): the side heads' angles (this tick's and last tick's), the cooldowns of the side
/// heads' skulls, the charged skull counters, the block breaking countdown, and its synced data 17 to 19 (the entity ids -
/// network ids - the three heads aim at) and 20 (the invulnerability timer of the summoning).
#[derive(Clone, Debug, Default)]
pub struct WitherState {
    pub side_head_pitches: [f32; 2],
    pub side_head_yaws: [f32; 2],
    pub prev_side_head_pitches: [f32; 2],
    pub prev_side_head_yaws: [f32; 2],
    pub skull_cooldowns: [i32; 2],
    pub charged_skull_cooldowns: [i32; 2],
    pub block_breaking_cooldown: i32,
    pub tracked: [i32; 3],
    pub invulnerability: i32,
}

/// The zombie pigman's own state (`ZombiePigmanEntity`): the anger left in ticks (0: neutral), the delay before the angry
/// sound, and the walk target it had last tick (`angerTarget`: a change adds or removes the attacking speed boost).
#[derive(Clone, Debug, Default)]
pub struct PigmanState {
    pub anger: i32,
    pub sound_delay: i32,
    pub last_target: Option<u64>,
}

/// The tameable state of a wolf (`TameableEntity`, `WolfEntity`): the synced data 16 flags (1 sitting, 2 angry, 4
/// tamed), the owner name (17), the health copy (18, set by `mobAiTick`), begging (19), the collar colour (20) and the
/// shaking animation (server side: `wet`, `shaking`, the progress).
#[derive(Clone, Debug)]
pub struct TameState {
    pub tamed: bool,
    pub sitting: bool,
    pub angry: bool,
    pub owner: String,
    pub health_data: f32,
    pub begging: bool,
    pub collar: i32,
    pub wet: bool,
    pub shaking: bool,
    pub shake_progress: f32,
    pub last_shake_progress: f32,
    pub head_roll: f32,
    pub last_head_roll: f32,
    /// `SitGoal.enabledWithOwner`.
    pub sit_enabled: bool,
    /// An ocelot's cat type (synced data 18): 0 wild, 1 tuxedo, 2 tabby, 3 siamese.
    pub variant: i32,
    /// Counts the changes of the flags byte (synced data 16): the tracker resends it after a change and back.
    pub flags_version: u32,
    /// Counts the changes of the begging byte (synced data 19): a goal that stops and starts again in one tick leaves it dirty.
    pub begging_version: u32,
}

impl TameState {
    pub fn set_begging(&mut self, v: bool) {
        if self.begging != v {
            self.begging = v;
            self.begging_version += 1;
        }
    }

    pub fn set_angry(&mut self, v: bool) {
        if self.angry != v {
            self.angry = v;
            self.flags_version += 1;
        }
    }

    pub fn set_sitting(&mut self, v: bool) {
        if self.sitting != v {
            self.sitting = v;
            self.flags_version += 1;
        }
    }

    pub fn set_tamed(&mut self, v: bool) {
        if self.tamed != v {
            self.tamed = v;
            self.flags_version += 1;
        }
    }
}

impl Default for TameState {
    fn default() -> Self {
        Self {
            tamed: false,
            sitting: false,
            angry: false,
            owner: String::new(),
            health_data: 1.0,
            begging: false,
            collar: 14,
            wet: false,
            shaking: false,
            shake_progress: 0.0,
            last_shake_progress: 0.0,
            head_roll: 0.0,
            last_head_roll: 0.0,
            sit_enabled: false,
            variant: 0,
            flags_version: 0,
            begging_version: 0,
        }
    }
}

/// A horse's own state (`HorseBaseEntity`): the synced data 16 flags (2 tame, 4 saddled, 8 chest, 16 bred, 32 eating
/// hay, 64 angry, 128 eating), 19 type, 20 variant, 21 owner, 22 armour tier, the timers, the temper and the jump
/// strength attribute's base (default 0.7).
#[derive(Clone, Debug)]
pub struct HorseState {
    pub flags: i32,
    /// How often `flags` changed (data watcher entry 16): the entry is dirty after a change even when it is back at the value it had.
    pub flags_version: u32,
    pub htype: i32,
    pub variant: i32,
    pub owner: String,
    pub armor: i32,
    pub eating_grass_ticks: i32,
    pub eating_ticks: i32,
    pub angry_ticks: i32,
    /// The field `type` (the rearing counter, set to 1 now and then).
    pub rear_counter: i32,
    pub cooldown: i32,
    pub temper: i32,
    pub has_bred: bool,
    pub jump_base: f64,
    /// The modifiers of the `horse.jumpStrength` attribute (nothing in the game adds one; a saved file can).
    pub jump_mods: ModList,
    /// The attribute instances `changed` (insertion order) since the tracker last sent them.
    pub changed: Vec<&'static str>,
    /// Somebody rides it (set at the start of its tick: `isDead()` reads it).
    pub ridden: bool,
    /// `soundTicks` (the gallop), `jumpStrength`, `jumping`, `inAir`, the angry animation (`lastAngryAnimationProgress`
    /// moves the rider) and the inventory (`AnimalInventory`: slot 0 the saddle, slot 1 the armour, 2.. a donkey's or
    /// mule's chest; 2 slots, 17 with a chest on a donkey or mule).
    pub sound_ticks: i32,
    pub jump_strength: f32,
    pub jumping: bool,
    pub in_air: bool,
    pub angry_anim: f32,
    pub last_angry_anim: f32,
    /// `eatingGrassAnimationProgress` / `lastEatingGrassAnimationProgress` and `eatingAnimationProgress` / `lastEatingAnimationProgress`
    /// (the head to the grass, the mouth): stepped by `HorseBaseEntity.tick`.
    pub grass_anim: f32,
    pub last_grass_anim: f32,
    pub eating_anim: f32,
    pub last_eating_anim: f32,
    /// The progresses are stepped by a client's tick (a mob of a server game): the renderer reads them instead of deriving them from
    /// the tick counter.
    pub anim_driven: bool,
    pub inventory: Vec<Option<crate::item::ItemStack>>,
    /// The base of the maximum health attribute, a double (a foal's is a third of a sum): none while it is the float
    /// `max_health` widened.
    pub max_health_base: Option<f64>,
}

impl Default for HorseState {
    fn default() -> Self {
        Self {
            flags: 0,
            flags_version: 0,
            htype: 0,
            variant: 0,
            owner: String::new(),
            armor: 0,
            eating_grass_ticks: 0,
            eating_ticks: 0,
            angry_ticks: 0,
            rear_counter: 0,
            cooldown: 0,
            temper: 0,
            has_bred: false,
            jump_base: 0.7,
            jump_mods: ModList::new(),
            changed: vec!["generic.maxHealth", "generic.movementSpeed"],
            ridden: false,
            sound_ticks: 0,
            jump_strength: 0.0,
            jumping: false,
            in_air: false,
            angry_anim: 0.0,
            last_angry_anim: 0.0,
            grass_anim: 0.0,
            last_grass_anim: 0.0,
            eating_anim: 0.0,
            last_eating_anim: 0.0,
            anim_driven: false,
            inventory: vec![None, None],
            max_health_base: None,
        }
    }
}

impl HorseState {
    pub fn flag(&self, f: i32) -> bool {
        self.flags & f != 0
    }

    pub fn set_flag(&mut self, f: i32, v: bool) {
        let before = self.flags;
        if v {
            self.flags |= f;
        } else {
            self.flags &= !f;
        }
        // `setHorseFlag` is an `update(16, ..)` of the data watcher: dirty when the value changed, and it stays dirty if it changes back
        if self.flags != before {
            self.flags_version += 1;
        }
    }

    /// The end of `HorseBaseEntity.tick`: the three animation progresses follow the flags - the head to the grass (flag 32), the
    /// rearing (flag 64; the rider is moved by it, and not rearing the jump flag falls) and the mouth (flag 128).
    pub fn step_animations(&mut self) {
        self.last_grass_anim = self.grass_anim;
        if self.flag(32) {
            self.grass_anim += (1.0f32 - self.grass_anim) * 0.4f32 + 0.05f32;
            if self.grass_anim > 1.0f32 {
                self.grass_anim = 1.0f32;
            }
        } else {
            self.grass_anim += (0.0f32 - self.grass_anim) * 0.4f32 - 0.05f32;
            if self.grass_anim < 0.0f32 {
                self.grass_anim = 0.0f32;
            }
        }
        self.last_angry_anim = self.angry_anim;
        if self.flag(64) {
            self.last_grass_anim = 0.0f32;
            self.grass_anim = 0.0f32;
            self.angry_anim += (1.0f32 - self.angry_anim) * 0.4f32 + 0.05f32;
            if self.angry_anim > 1.0f32 {
                self.angry_anim = 1.0f32;
            }
        } else {
            self.jumping = false;
            self.angry_anim += (0.8f32 * self.angry_anim * self.angry_anim * self.angry_anim - self.angry_anim) * 0.6f32 - 0.05f32;
            if self.angry_anim < 0.0f32 {
                self.angry_anim = 0.0f32;
            }
        }
        self.last_eating_anim = self.eating_anim;
        if self.flag(128) {
            self.eating_anim += (1.0f32 - self.eating_anim) * 0.7f32 + 0.05f32;
            if self.eating_anim > 1.0f32 {
                self.eating_anim = 1.0f32;
            }
        } else {
            self.eating_anim += (0.0f32 - self.eating_anim) * 0.7f32 - 0.05f32;
            if self.eating_anim < 0.0f32 {
                self.eating_anim = 0.0f32;
            }
        }
    }

    /// `HorseBaseEntity.isDead()` (movement blocked): ridden and saddled, or eating hay, or rearing.
    pub fn movement_blocked(&self) -> bool {
        if self.ridden && self.flag(4) {
            true
        } else {
            self.flag(32) || self.flag(64)
        }
    }

    pub fn note_changed(&mut self, name: &'static str) {
        if !self.changed.contains(&name) {
            self.changed.push(name);
        }
    }
}

/// The slime's own state (`SlimeEntity`): its size (synced data 16) and the jump timer.
#[derive(Clone, Debug)]
pub struct SlimeState {
    pub size: i32,
    pub jump_timer: i32,
    /// A magma cube (`MagmaCubeEntity`).
    pub magma: bool,
    /// `targetStretch`, `stretch` and `lastStretch` (the squash of a landing and the stretch of a jump, drawn by the renderer).
    pub target_stretch: f32,
    pub stretch: f32,
    pub last_stretch: f32,
}

impl Default for SlimeState {
    fn default() -> Self {
        Self { size: 1, jump_timer: 0, magma: false, target_stretch: 0.0, stretch: 0.0, last_stretch: 0.0 }
    }
}

/// The enderman's own state (`EndermanEntity`).
#[derive(Clone, Debug, Default)]
pub struct EnderState {
    pub target_far_away_ticks: i32,
    pub ticks_since_creepy_sound: i32,
    pub last_target: Option<u64>,
    pub attacked_by_player: bool,
    pub carried_block: i32,
    pub carried_meta: i32,
}

/// The squid's own state (`SquidEntity`): tentacle animation and the swim target.
#[derive(Clone, Debug, Default)]
pub struct SquidState {
    pub body_pitch: f32,
    pub body_roll: f32,
    pub tentacle_movement: f32,
    pub tentacle_rotation: f32,
    /// `lastBodyPitch`, `lastBodyRoll`, `lastTentacleMovement`, `lastTentacleRotation`: the values of the tick before (the renderer
    /// interpolates from them; `SquidEntity.mobTick` copies the current ones in first).
    pub last_body_pitch: f32,
    pub last_body_roll: f32,
    pub last_tentacle_movement: f32,
    pub last_tentacle_rotation: f32,
    pub speed: f32,
    pub tentacle_speed: f32,
    pub rotation_speed: f32,
    pub target_x: f32,
    pub target_y: f32,
    pub target_z: f32,
}

/// A `PathFinderMobEntity` (`MobEntity`) of one of the kinds - animals (`AnimalEntity`, `PassiveEntity`): chicken (0.3 x 0.7,
/// 4 health, speed 0.25, flaps, lays eggs), pig (0.9 x 0.9, 10, 0.25), cow (0.9 x 1.3, 10, 0.2F), sheep (0.9 x 1.3, 8,
/// 0.23F, eats grass) - or monsters (`MonsterEntity`): zombie (0.6 x 1.8, 20, 0.23F, armor 2, burns in daylight),
/// skeleton (0.6 x 1.8, 20, 0.25, burns, avoids the sun), creeper (0.6 x 1.8, 20, 0.25, a fuse).
#[derive(Debug)]
pub struct PathMob {
    pub kind: MobKind,
    pub base: EntityBase,
    pub living: LivingBase,
    pub mob: MobBase,
    pub nav: Held<crate::world::ai::Navigation>,
    pub mv: crate::world::ai::MoveControl,
    pub look: crate::world::ai::LookControl,
    pub goals: Held<GoalSelector>,
    pub targets: Held<TargetSelector>,
    pub flap_progress: f32,
    pub flap_speed: f32,
    pub last_flap_speed: f32,
    pub last_flap_progress: f32,
    pub flapping: f32,
    pub lay_egg_cooldown: i32,
    /// `PassiveEntity` breeding age (synced data 12), `AnimalEntity.inLoveTimer`, `breedingTicks`.
    pub age: i32,
    pub in_love: i32,
    pub breeding_ticks: i32,
    /// Sheep: `eatGrassTimer` (sheared and colour are in the loot).
    pub eat_grass_timer: i32,
    /// The old AI's `PathFinderMobEntity.path` (spiders) and `fastMovementCooldown`.
    pub old_path: Option<crate::world::ai::Path>,
    pub fast_movement_cooldown: i32,
    pub squid: SquidState,
    pub slime: SlimeState,
    pub ender: EnderState,
    pub pigman: PigmanState,
    pub ghast: GhastState,
    pub blaze: BlazeState,
    /// Persisted kind state: skeleton type, creeper powered / fuse time / explosion radius, zombie baby / villager /
    /// conversion time.
    pub skeleton_type: i32,
    pub creeper_powered: bool,
    pub creeper_fuse_time: i32,
    pub creeper_radius: i32,
    pub zombie_baby: bool,
    pub zombie_villager: bool,
    pub zombie_conversion: i32,
    pub tame: TameState,
    /// A villager's own state (default for the other kinds).
    pub vil: crate::village::VillagerState,
    /// `SilverfishEntity.delay`: the call for help counting down.
    pub silverfish_delay: i32,
    pub witch: WitchState,
    /// Dynamic Mob Difficulty (an extension): `Some` once the mob has ticked with the extension on and is a kind it scales. Never saved.
    pub dmd: Option<crate::dmd_ext::DmdMobState>,
}

#[allow(clippy::clone_on_copy)]
impl Clone for PathMob {
    fn clone(&self) -> Self {
        Self {
            kind: self.kind.clone(),
            base: self.base.clone(),
            living: self.living.clone(),
            mob: self.mob.clone(),
            nav: self.nav.clone(),
            mv: self.mv.clone(),
            look: self.look.clone(),
            goals: self.goals.clone(),
            targets: self.targets.clone(),
            flap_progress: self.flap_progress.clone(),
            flap_speed: self.flap_speed.clone(),
            last_flap_speed: self.last_flap_speed.clone(),
            last_flap_progress: self.last_flap_progress.clone(),
            flapping: self.flapping.clone(),
            lay_egg_cooldown: self.lay_egg_cooldown.clone(),
            age: self.age.clone(),
            in_love: self.in_love.clone(),
            breeding_ticks: self.breeding_ticks.clone(),
            eat_grass_timer: self.eat_grass_timer.clone(),
            old_path: self.old_path.clone(),
            fast_movement_cooldown: self.fast_movement_cooldown.clone(),
            squid: self.squid.clone(),
            slime: self.slime.clone(),
            ender: self.ender.clone(),
            pigman: self.pigman.clone(),
            ghast: self.ghast.clone(),
            blaze: self.blaze.clone(),
            skeleton_type: self.skeleton_type.clone(),
            creeper_powered: self.creeper_powered.clone(),
            creeper_fuse_time: self.creeper_fuse_time.clone(),
            creeper_radius: self.creeper_radius.clone(),
            zombie_baby: self.zombie_baby.clone(),
            zombie_villager: self.zombie_villager.clone(),
            zombie_conversion: self.zombie_conversion.clone(),
            tame: self.tame.clone(),
            vil: self.vil.clone(),
            silverfish_delay: self.silverfish_delay.clone(),
            witch: self.witch.clone(),
            dmd: self.dmd.clone(),
        }
    }

    /// Field by field, so the buffers `self` holds are reused (the entity tick keeps a scratch copy: `World::tick_entity_with`).
    fn clone_from(&mut self, source: &Self) {
        self.clone_light(source);
        self.clone_heavy(source);
    }
}

impl PathMob {
    /// VOX: a villager lying in its bed (`flag::SLEEPING_NOW`). A sleeper is pinned like a sleeping player: no entity pushes it (or is pushed by it),
    /// the flow of water does not move it (`World::push_away_colliding`, `is_pushable`, the mob ticks).
    #[inline]
    pub fn vox_asleep(&self) -> bool {
        self.kind == MobKind::Villager && self.vil.vox.as_deref().is_some_and(|v| v.flags & crate::vox_ext::types::flag::SLEEPING_NOW != 0)
    }

    /// Every field but the heavy ones (`Held`), field by field so the buffers `self` holds are reused.
    pub fn clone_light(&mut self, source: &Self) {
        // (every field named, so a new one is a compile error here)
        let PathMob {
            kind: _,
            base: _,
            living: _,
            mob: _,
            nav: _,
            mv: _,
            look: _,
            goals: _,
            targets: _,
            flap_progress: _,
            flap_speed: _,
            last_flap_speed: _,
            last_flap_progress: _,
            flapping: _,
            lay_egg_cooldown: _,
            age: _,
            in_love: _,
            breeding_ticks: _,
            eat_grass_timer: _,
            old_path: _,
            fast_movement_cooldown: _,
            squid: _,
            slime: _,
            ender: _,
            pigman: _,
            ghast: _,
            blaze: _,
            skeleton_type: _,
            creeper_powered: _,
            creeper_fuse_time: _,
            creeper_radius: _,
            zombie_baby: _,
            zombie_villager: _,
            zombie_conversion: _,
            tame: _,
            vil: _,
            silverfish_delay: _,
            witch: _,
            dmd: _,
        } = source;
        self.kind.clone_from(&source.kind);
        self.base.clone_from(&source.base);
        self.living.clone_light(&source.living);
        self.mob.clone_from(&source.mob);
        self.mv.clone_from(&source.mv);
        self.look.clone_from(&source.look);
        self.flap_progress.clone_from(&source.flap_progress);
        self.flap_speed.clone_from(&source.flap_speed);
        self.last_flap_speed.clone_from(&source.last_flap_speed);
        self.last_flap_progress.clone_from(&source.last_flap_progress);
        self.flapping.clone_from(&source.flapping);
        self.lay_egg_cooldown.clone_from(&source.lay_egg_cooldown);
        self.age.clone_from(&source.age);
        self.in_love.clone_from(&source.in_love);
        self.breeding_ticks.clone_from(&source.breeding_ticks);
        self.eat_grass_timer.clone_from(&source.eat_grass_timer);
        self.old_path.clone_from(&source.old_path);
        self.fast_movement_cooldown.clone_from(&source.fast_movement_cooldown);
        self.squid.clone_from(&source.squid);
        self.slime.clone_from(&source.slime);
        self.ender.clone_from(&source.ender);
        self.pigman.clone_from(&source.pigman);
        self.ghast.clone_from(&source.ghast);
        self.blaze.clone_from(&source.blaze);
        self.skeleton_type.clone_from(&source.skeleton_type);
        self.creeper_powered.clone_from(&source.creeper_powered);
        self.creeper_fuse_time.clone_from(&source.creeper_fuse_time);
        self.creeper_radius.clone_from(&source.creeper_radius);
        self.zombie_baby.clone_from(&source.zombie_baby);
        self.zombie_villager.clone_from(&source.zombie_villager);
        self.zombie_conversion.clone_from(&source.zombie_conversion);
        self.tame.clone_from(&source.tame);
        self.vil.clone_from(&source.vil);
        self.silverfish_delay.clone_from(&source.silverfish_delay);
        self.witch.clone_from(&source.witch);
        self.dmd.clone_from(&source.dmd);
    }

    /// The heavy fields (the navigation, the goal and target selectors and the attribute modifier lists).
    pub fn clone_heavy(&mut self, source: &Self) {
        self.nav.clone_from(&source.nav);
        self.goals.clone_from(&source.goals);
        self.targets.clone_from(&source.targets);
        self.living.clone_heavy(&source.living);
    }

    /// The entity tick's working copy (`self`, a scratch one) takes the heavy fields of the entity in the map and leaves it hollow ones.
    pub fn exchange_heavy(&mut self, src: &mut Self) {
        self.nav.exchange(&mut src.nav);
        self.goals.exchange(&mut src.goals);
        self.targets.exchange(&mut src.targets);
        self.living.exchange_heavy(&mut src.living);
    }
}

/// `PlayerAbilities`.
#[derive(Clone, Debug)]
pub struct PlayerAbilities {
    pub invulnerable: bool,
    pub flying: bool,
    pub allow_flying: bool,
    pub creative_mode: bool,
    pub may_build: bool,
    pub fly_speed: f32,
    pub walk_speed: f32,
}

impl Default for PlayerAbilities {
    fn default() -> Self {
        Self { invulnerable: false, flying: false, allow_flying: false, creative_mode: false, may_build: true, fly_speed: 0.05, walk_speed: 0.1 }
    }
}

/// `PlayerEntity` / `ServerPlayerEntity` (the game state; the connection's state is the server's). 0.6 x 1.8, 20 health,
/// eye height 1.62 (0 on the server: `ServerPlayerEntity.setEyeHeight`).
#[derive(Clone, Debug)]
pub struct PlayerEntity {
    pub base: EntityBase,
    pub living: LivingBase,
    pub name: String,
    pub abilities: PlayerAbilities,
    /// `inventory.selectedSlot`.
    pub selected_slot: i32,
    /// `interactionManager.getGameMode().getId()`.
    pub game_mode: i32,
    /// `HungerManager`: food level, saturation, exhaustion, the starvation / regeneration timer.
    pub food_level: i32,
    pub saturation: f32,
    pub exhaustion: f32,
    pub starvation_timer: i32,
    pub last_food_level: i32,
    pub xp_cooldown: i32,
    pub pressed_jump_twice_timer: i32,
    pub bob: f32,
    pub last_bob: f32,
    /// `minecartTravelStartPos`.
    pub minecart_travel_start: Option<(i32, i32, i32)>,
    /// The client's body: the local statistics (`Stat.local`: minutes played, the distances, jumps) its ticks count, (statistic id, amount)
    /// in order, for the client to hand to `PlayerStats` (`LocalClientPlayerEntity.incrementStat` keeps only the local ones; the server's
    /// players have no list: it sends the others as packets and counts none of these).
    pub local_stats: Option<Vec<(i32, i32)>>,
    /// `armSwinging`, `armSwingingTicks`.
    pub arm_swinging: bool,
    pub arm_swinging_ticks: i32,
    /// The cape's tracked position (render only).
    pub cape: [f64; 6],
    pub xp_level: i32,
    pub xp: i32,
    pub xp_progress: f32,
    /// `getScore()` (synced data 18) and `lastXpSoundTime`.
    pub score: i32,
    pub last_xp_sound_time: i32,
    /// `ServerPlayerEntity.spawnProtectionTicks`.
    pub spawn_protection_ticks: i32,
    pub inventory: crate::inventory::PlayerInventory,
    /// `PlayerEntity.playerMenu`'s grid, result and dragging state, and another menu while one is open (`menu`).
    pub menu: crate::menu::PlayerMenu,
    pub open_menu: Option<crate::menu::PlayerMenu>,
    /// The player flags byte (synced data 16: bit 1 hides the cape).
    pub player_flags: i8,
    /// `LivingEntity.itemsInHands`: the equipment as last seen (held item, boots .. helmet), and the attack damage
    /// modifiers the held tool or weapon gave.
    pub last_equipment: [Option<crate::item::ItemStack>; 5],
    pub attack_mods: ModList,
    /// The base of the `generic.attackDamage` attribute (1.0; a player file can say another).
    pub attack_base: f64,
    /// `itemInUse` (as the inventory slot it is in) and `itemUseTimer`.
    pub item_in_use: Option<usize>,
    pub item_use_timer: i32,
    /// `fishingBobber`: the entity id of the bobber this player cast (None: none out).
    pub fish_hook: Option<u64>,
    /// `sleepingPos` (set by `trySleep`, kept after waking), `sleepingTime`.
    pub sleeping_pos: Option<(i32, i32, i32)>,
    pub sleeping_time: i32,
    /// `getSpawnPoint()` (a bed) and `isRespawnForced()`.
    pub spawn_point: Option<(i32, i32, i32)>,
    pub respawn_forced: bool,
    /// `getDamageTracker()`.
    pub tracker: DamageTracker,
    /// `getEnderChestInventory()`: the 27 slots (`EnderItems` in the save data).
    pub ender_items: Vec<Option<crate::item::ItemStack>>,
    /// The oracle walk probe's hand-moved body (`eyeHeight` 1.62 with `y` set to the eyes): vanilla's `baseTick` eyes are `y + 1.62`
    /// over that `y`. Off for the sandbox body, which has the same data but stands for the server player at `y - eyeHeight`.
    pub eyes_over_y: bool,
}

/// The game mode id of the extension `spectator-mode`.
pub const SPECTATOR: i32 = 3;

impl PlayerEntity {
    /// `GameMode.byId(id)`: the ids -1 (NOT_SET), 0, 1 and 2; any other id is SURVIVAL. The id 3 (SPECTATOR, the extension
    /// `spectator-mode`) is read as survival here, as in vanilla; the server puts a saved 3 back where the extension is on
    /// (`Net::restore_spectator`).
    pub fn game_mode_by_id(id: i32) -> i32 {
        if (-1..=2).contains(&id) { id } else { 0 }
    }

    /// Game mode 3 (SPECTATOR, the extension `spectator-mode`).
    pub fn is_spectator(&self) -> bool {
        self.game_mode == SPECTATOR
    }

    /// `GameMode.apply(abilities)` for this player's game mode: creative may fly, builds instantly and is invulnerable; any other
    /// mode takes those away (and stops the flight); adventure may not modify the world.
    pub fn apply_game_mode(&mut self) {
        // SPECTATOR (extension): flies always, through blocks, invulnerable (only the void and /kill hurt), builds nothing
        self.base.no_clip = self.game_mode == SPECTATOR;
        let a = &mut self.abilities;
        if self.game_mode == SPECTATOR {
            a.allow_flying = true;
            a.flying = true;
            a.creative_mode = false;
            a.invulnerable = true;
            a.may_build = false;
            self.base.on_ground = false;
            return;
        }
        if self.game_mode == 1 {
            a.allow_flying = true;
            a.creative_mode = true;
            a.invulnerable = true;
        } else {
            a.allow_flying = false;
            a.creative_mode = false;
            a.invulnerable = false;
            a.flying = false;
        }
        a.may_build = self.game_mode != 2;
    }

    /// `incrementStat(stat, amount)` of a local statistic: counted by the client's body only.
    pub fn local_stat(&mut self, stat: i32, amount: i32) {
        if let Some(list) = &mut self.local_stats {
            list.push((stat, amount));
        }
    }

    /// `bp_more_stats`: the counters the client's body keeps per tick (time since the last death and rest, time spent sneaking).
    pub fn local_tick_stats_bp(&mut self) {
        use crate::bp_ext::stats as bs;
        self.local_stat(bs::TIME_SINCE_DEATH, 1);
        self.local_stat(bs::TIME_SINCE_REST, 1);
        if self.base.sneaking {
            self.local_stat(bs::SNEAK_TIME, 1);
        }
    }

    /// The index the selected item is read at: `PlayerInventory.getSelectedItem` is null unless `0 <= selectedSlot < 9`
    /// (a saved player file can say anything), and an index of 36 or more reads an empty slot (`MainSlots`).
    pub fn held_idx(&self) -> usize {
        if (0..9).contains(&self.selected_slot) { self.selected_slot as usize } else { usize::MAX }
    }

    /// `PlayerEntity.getEquipment(slot)`: 0 the selected hotbar item, 1-4 the armour.
    pub fn equipment(&self, slot: usize) -> Option<&crate::item::ItemStack> {
        if slot == 0 {
            self.inventory.items.get(self.held_idx()).and_then(|s| s.as_ref())
        } else {
            self.inventory.armor[slot - 1].as_ref()
        }
    }
}

/// `Item.getAttributeModifiers()`: the attack damage a tool (`ToolItem`: shovel 1, pickaxe 2, axe 3) or a sword (4)
/// adds, plus its tier's (wood 0, stone 1, iron 2, diamond 3, gold 0).
pub fn item_attack_modifier(id: i32) -> Option<AttrMod> {
    let (base, tier, name) = match id {
        256 => (1.0f32, 2.0f32, "Tool modifier"),
        257 => (2.0, 2.0, "Tool modifier"),
        258 => (3.0, 2.0, "Tool modifier"),
        269 => (1.0, 0.0, "Tool modifier"),
        270 => (2.0, 0.0, "Tool modifier"),
        271 => (3.0, 0.0, "Tool modifier"),
        273 => (1.0, 1.0, "Tool modifier"),
        274 => (2.0, 1.0, "Tool modifier"),
        275 => (3.0, 1.0, "Tool modifier"),
        277 => (1.0, 3.0, "Tool modifier"),
        278 => (2.0, 3.0, "Tool modifier"),
        279 => (3.0, 3.0, "Tool modifier"),
        284 => (1.0, 0.0, "Tool modifier"),
        285 => (2.0, 0.0, "Tool modifier"),
        286 => (3.0, 0.0, "Tool modifier"),
        267 => (4.0, 2.0, "Weapon modifier"),
        268 => (4.0, 0.0, "Weapon modifier"),
        272 => (4.0, 1.0, "Weapon modifier"),
        276 => (4.0, 3.0, "Weapon modifier"),
        283 => (4.0, 0.0, "Weapon modifier"),
        _ => return None,
    };
    Some(AttrMod { name: mc_jvm::JString::from(name), amount: (base + tier) as f64, operation: 0, id: (0xCB3F55D3645C4F38u64 as i64, 0xA4979C13A33DB5CFu64 as i64) })
}

/// What a living entity drops when it dies (`dropItems`), with the state it depends on.
#[derive(Clone, Debug, Default)]
pub enum Loot {
    #[default]
    None,
    Chicken,
    Pig { saddled: bool },
    Cow,
    Sheep { sheared: bool, color: i32 },
    /// `MobEntity.dropItems` of `getDropItem` (rotten flesh): `nextInt(3)` of them.
    Zombie,
    /// `ZombiePigmanEntity.dropItems`: `nextInt(2)` rotten flesh, then `nextInt(2)` gold nuggets (a gold ingot as the rare drop).
    Pigman,
    /// `nextInt(3)` arrows, then `nextInt(3)` bones.
    Skeleton,
    /// `nextInt(3)` gunpowder.
    Creeper,
    /// `nextInt(3)` string (a player kill adds spider eyes: not reachable).
    Spider,
    /// `nextInt(3) + 1` ink sacs.
    Squid,
    /// A size 1 slime's slimeballs (`getDropItem`), `nextInt(3)`; larger ones drop nothing.
    Slime { size: i32 },
    /// `MagmaCubeEntity.dropItems`: `nextInt(4) - 2` magma cream for a size above 1 (no draw below).
    MagmaCube { size: i32 },
    /// `nextInt(2)` ender pearls.
    Enderman,
    /// `GhastEntity.dropItems`: `nextInt(2)` ghast tears, then `nextInt(3)` gunpowder.
    Ghast,
    /// `BlazeEntity.dropItems`: `nextInt(2)` blaze rods, for a player kill only.
    Blaze,
    /// `EnderDragonEntity`: nothing is dropped (its experience comes with its death sequence).
    EnderDragon,
    /// `SkeletonEntity.dropItems` of a wither skeleton: `nextInt(3) - 1` coal, then `nextInt(3)` bones; the rare drop is a
    /// skull (damage 1).
    WitherSkeleton,
    /// `IronGolemEntity.dropItems`: `nextInt(3)` poppies, `3 + nextInt(3)` iron ingots.
    IronGolem,
    /// `SnowGolemEntity.dropItems`: `nextInt(16)` snowballs.
    SnowGolem,
    /// `WitherEntity.dropItems`: one nether star (no draw).
    Wither,
    /// A horse's drop (`getDropItem` with its draw by the type, then `nextInt(3)` of them).
    Horse,
    /// `WitchEntity.dropItems`: `nextInt(3) + 1` rolls of one of eight items, each `nextInt(3)` times.
    Witch,
    /// `SilverfishEntity`: `getDropItem` is 0, nothing drops (a monster all the same).
    Silverfish,
}

/// An `AttributeModifier` (operation 0: add to the base, 1: add base times the amount, 2: multiply the total by 1 +
/// amount); the id is random in the original.
#[derive(Debug)]
pub struct AttrMod {
    pub name: mc_jvm::JString,
    pub amount: f64,
    pub operation: i32,
    pub id: (i64, i64),
}

impl Clone for AttrMod {
    fn clone(&self) -> Self {
        Self { name: self.name.clone(), amount: self.amount, operation: self.operation, id: self.id }
    }

    fn clone_from(&mut self, source: &Self) {
        let AttrMod { name: _, amount: _, operation: _, id: _ } = source;
        self.name.clone_from(&source.name);
        self.amount = source.amount;
        self.operation = source.operation;
        self.id = source.id;
    }
}

/// `UUID.hashCode()`.
fn uuid_hash(id: (i64, i64)) -> i32 {
    let hilo = id.0 ^ id.1;
    ((hilo >> 32) as i32) ^ (hilo as i32)
}

/// The modifiers of one attribute instance (`ModifiableEntityAttributeInstance`): the insertion order, and how large each
/// operation's `HashSet` (`modifiersByOperation`) has been. A Java `HashSet` never gives its table back: it doubles when a
/// 13th (25th ..) element goes in and stays that size after elements leave, and the table size decides the order of the
/// iteration (the packet's and the NBT's modifier lists, `computeValue`'s sums). So `peak` counts the most elements each
/// operation's set ever held.
#[derive(Debug, Default)]
pub struct ModList {
    list: Vec<AttrMod>,
    peak: [usize; 3],
}

impl Clone for ModList {
    fn clone(&self) -> Self {
        Self { list: self.list.clone(), peak: self.peak }
    }

    fn clone_from(&mut self, source: &Self) {
        let ModList { list: _, peak: _ } = source;
        self.list.clone_from(&source.list);
        self.peak = source.peak;
    }
}

impl ModList {
    pub fn new() -> Self {
        Self::default()
    }

    /// `addModifier` (the caller removes an equal UUID first, as the original throws on a repeated one): the new modifier is last
    /// in its set.
    pub fn push(&mut self, m: AttrMod) {
        let op = m.operation;
        self.list.push(m);
        if (0..3).contains(&op) {
            let n = self.list.iter().filter(|x| x.operation == op).count();
            let p = &mut self.peak[op as usize];
            *p = (*p).max(n);
        }
    }

    /// `removeModifier` of every modifier the closure drops (the table sizes stay).
    pub fn retain<F: FnMut(&AttrMod) -> bool>(&mut self, f: F) {
        self.list.retain(f);
    }

    pub fn remove(&mut self, i: usize) -> AttrMod {
        self.list.remove(i)
    }

    /// `clearModifiers` (the table sizes stay).
    pub fn clear(&mut self) {
        self.list.clear();
    }

    /// The table size of the `HashSet` of one operation: 16 buckets, doubled when a 13th (25th ..) element went in.
    fn table(&self, op: usize) -> usize {
        table_size(self.peak[op])
    }

    /// `of_operation(op)` visited without the `Vec` when the set holds at most one modifier (one element has only one order): the same elements in the same order.
    #[inline]
    pub fn for_each_of_operation<'a, F: FnMut(&'a AttrMod)>(&'a self, op: i32, mut f: F) {
        let mut it = self.list.iter().filter(|m| m.operation == op);
        match (it.next(), it.next()) {
            (None, _) => {}
            (Some(m), None) => f(m),
            (Some(_), Some(_)) => {
                for m in self.of_operation(op) {
                    f(m);
                }
            }
        }
    }

    /// `getModifiers(operation)` in the iteration order of its `HashSet`: by bucket of its table (`HashMap.hash` of the UUID's
    /// hash), a bucket in insertion order (a resize splits a bucket without reordering it).
    pub fn of_operation(&self, op: i32) -> Vec<&AttrMod> {
        let mut set: Vec<&AttrMod> = self.list.iter().filter(|m| m.operation == op).collect();
        if (0..3).contains(&op) {
            let cap = self.table(op as usize);
            set.sort_by_key(|m| hash_bucket(m, cap));
        }
        set
    }
}

impl std::ops::Deref for ModList {
    type Target = [AttrMod];
    fn deref(&self) -> &[AttrMod] {
        &self.list
    }
}

impl std::ops::DerefMut for ModList {
    fn deref_mut(&mut self) -> &mut [AttrMod] {
        &mut self.list
    }
}

impl From<Vec<AttrMod>> for ModList {
    fn from(v: Vec<AttrMod>) -> Self {
        let mut l = ModList::new();
        for m in v {
            l.push(m);
        }
        l
    }
}

/// The table of a Java 8 `HashSet` that held at most `n` elements: 16 buckets, doubled when the size passes 3/4 of it.
fn table_size(n: usize) -> usize {
    let mut cap = 16usize;
    while n > cap * 3 / 4 {
        cap *= 2;
    }
    cap
}

fn hash_bucket(m: &AttrMod, cap: usize) -> usize {
    let h = uuid_hash(m.id);
    ((h ^ ((h as u32) >> 16) as i32) as usize) & (cap - 1)
}

/// The order `ModifiableEntityAttributeInstance.getModifiers()` gives the modifiers in (the order a packet or the NBT
/// lists them in): a new `HashSet` filled with the operation 0 set, then the operation 1 and the operation 2 sets, each
/// a `HashSet` of its own (in its own table size: see [`ModList`]).
pub fn java_modifier_order(mods: &ModList) -> Vec<AttrMod> {
    // each operation's own set, iterated in its own table's order ...
    let mut v: Vec<&AttrMod> = Vec::new();
    for op in 0..3 {
        v.extend(mods.of_operation(op));
    }
    // ... poured into a new HashSet in that order (a table of 16 growing as it fills: by bucket of the final table, ties in
    // the filling order)
    let cap = table_size(v.len());
    v.sort_by_key(|m| hash_bucket(m, cap));
    v.into_iter().cloned().collect()
}

/// `ModifiableAttributeInstance.computeValue()` clamped at 0 by a `RangedAttribute` (the modifiers of one operation in
/// the order of their set): the base plus the modifiers of operation 0, then operation 1 (times that base) and operation 2
/// (multiplying the total).
pub fn attribute_value(base: f64, mods: &ModList) -> f64 {
    // (`RangedEntityAttribute.clamp`: `if (value < min) value = min`: -0.0 and NaN stay)
    let v = compute_value(base, mods);
    if v < 0.0 { 0.0 } else { v }
}

/// `computeValue()` before the attribute's clamp.
pub fn compute_value(base: f64, mods: &ModList) -> f64 {
    // (no modifier: every loop below is empty and the answer is the base as it is; the common case of a mob tick, which asks for the movement speed)
    if mods.is_empty() {
        return base;
    }
    let mut base = base;
    mods.for_each_of_operation(0, |m| base += m.amount);
    let mut r = base;
    mods.for_each_of_operation(1, |m| r += base * m.amount);
    mods.for_each_of_operation(2, |m| r *= 1.0 + m.amount);
    r
}

impl AttrMod {
    /// `AttributeModifier.isSerialized()`: false (`setSerialized(false)`) for the sprinting speed boost, a fleeing animal's
    /// speed bonus, a zombie pigman's and an enderman's attacking speed boosts and a witch's drinking penalty: they are not saved.
    pub fn serialized(&self) -> bool {
        const NOT_SAVED: [(i64, i64); 8] = [
            (0x662A_6B8D_DA3E_4C1C_u64 as i64, 0x8813_96EA_6097_278D_u64 as i64),
            (0xE199_AD21_BA8A_4C53_u64 as i64, 0x8D13_6182_D5C6_9D3A_u64 as i64),
            (0x4945_5A49_7EC5_45BA_u64 as i64, 0xB886_3B90_B23A_1718_u64 as i64),
            (0x020E_0DFB_87AE_4653_u64 as i64, 0x9556_8310_10E2_91A0_u64 as i64),
            (0x5CD1_7E52_A79A_43D3_u64 as i64, 0xA529_90FD_E04B_181E_u64 as i64),
            // Dynamic Mob Difficulty's three modifiers (an extension; vanilla mobs never have them)
            crate::dmd_ext::SPEED_UUID,
            crate::dmd_ext::DAMAGE_UUID,
            crate::dmd_ext::FOLLOW_UUID,
        ];
        !NOT_SAVED.contains(&self.id)
    }
}

/// A `StatusEffectInstance` (`splash` is never set; `permanent` is set by a client's packet 41 only).
#[derive(Clone, Debug, PartialEq)]
pub struct EffectInstance {
    pub id: i32,
    pub duration: i32,
    pub amplifier: i32,
    pub ambient: bool,
    /// `StatusEffectInstance.permanent` (only a client's: the packet's duration is 32767, the inventory shows `**:**`).
    pub permanent: bool,
}

/// What `ProtectionEnchantment.getExtraProtection` asks of a `DamageSource` (D197): `isOutOfWorld`, `isFire`, the identity
/// of `DamageSource.FALL`, `isExplosive` and `isProjectile`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DamageFlags {
    pub out_of_world: bool,
    pub fire: bool,
    pub fall: bool,
    pub explosive: bool,
    pub projectile: bool,
    /// The source entity is an `ArrowEntity` (`WitherEntity.takeDamage` at half health).
    pub arrow: bool,
    /// `DamageSource.ANVIL` / `FALLING_BLOCK` (`LivingEntity.takeDamage`: a worn helmet takes the wear and softens the blow).
    pub block: bool,
}

impl DamageFlags {
    pub const BLOCK: DamageFlags = DamageFlags { out_of_world: false, fire: false, fall: false, explosive: false, projectile: false, arrow: false, block: true };
    pub const FIRE: DamageFlags = DamageFlags { out_of_world: false, fire: true, fall: false, explosive: false, projectile: false, arrow: false, block: false };
    pub const FALL: DamageFlags = DamageFlags { out_of_world: false, fire: false, fall: true, explosive: false, projectile: false, arrow: false, block: false };
    pub const EXPLOSIVE: DamageFlags = DamageFlags { out_of_world: false, fire: false, fall: false, explosive: true, projectile: false, arrow: false, block: false };
    pub const PROJECTILE: DamageFlags = DamageFlags { out_of_world: false, fire: false, fall: false, explosive: false, projectile: true, arrow: false, block: false };
    /// `DamageSource.arrow(arrow, shooter)`: a projectile source whose entity is an arrow.
    pub const ARROW: DamageFlags = DamageFlags { out_of_world: false, fire: false, fall: false, explosive: false, projectile: true, arrow: true, block: false };
    pub const OUT_OF_WORLD: DamageFlags = DamageFlags { out_of_world: true, fire: false, fall: false, explosive: false, projectile: false, arrow: false, block: false };
}

/// The `LivingEntity` fields a mob's tick reads and writes (beyond `Entity`'s), and the entity's own Random.
#[derive(Debug)]
pub struct LivingBase {
    pub health: f32,
    pub max_health: f32,
    pub pitch: f32,
    pub last_pitch: f32,
    pub last_yaw: f32,
    pub head_yaw: f32,
    pub last_head_yaw: f32,
    pub body_yaw: f32,
    pub last_body_yaw: f32,
    /// `Entity.lastX` .. (set by `baseTick`).
    pub last_x: f64,
    pub last_y: f64,
    pub last_z: f64,
    pub in_water: bool,
    pub breath: i32,
    pub tilt: f32,
    pub last_tilt: f32,
    pub attack_timer: i32,
    /// `attacker` (an entity id) with `lastAttackedTime`, `playerHitTimer` and `attackingPlayer`.
    pub attacker: Option<u64>,
    pub last_attacked_time: i32,
    /// `getLastAttackedMob()` and `getLastAttackTime()` (a player's last victim).
    pub last_attacked_mob: Option<u64>,
    pub last_attack_time: i32,
    /// A horse's state.
    pub horse: Option<HorseState>,
    /// The ender dragon's state.
    pub dragon: Option<Box<DragonState>>,
    /// The wither's state.
    pub wither: Option<Box<WitherState>>,
    /// `isDead()` of a horse that eats hay or rears: its movement is blocked.
    pub movement_blocked: bool,
    /// `getEyeHeight()` as a share of the height (0.85; a wolf's 0.8).
    pub eye_factor: f32,
    /// A wolf's `takeDamage`: `sitGoal.setEnabledWithOwner(false)`, and a non-player attacker's damage is halved.
    pub is_wolf: bool,
    /// An enderman: its `takeDamage` (every source) first calls `setAngry(true)`.
    pub is_enderman: bool,
    /// A bat: its `takeDamage` wakes it (`setRoosting(false)`); a damage whose caller has no access to the flag (a fire
    /// or cactus touched while moving) sets `bat_woken`, which the bat's tick applies.
    pub is_bat: bool,
    pub bat_woken: bool,
    /// An enderman's synced data 18 (`isAngry`); set through [`LivingBase::set_ender_angry`].
    pub ender_angry: bool,
    /// Counts the changes of `ender_angry`: `setAngry(true)` then `setAngry(false)` in one tick leaves the entry dirty,
    /// so the tracker sends it although it is back at its value.
    pub ender_angry_version: u32,
    /// Counts the changes of a player's `absorption` (synced data 17, `setAbsorptionAmount`): an absorption effect that is added again
    /// takes its modifier off (4 -> 0) and puts it on (0 -> 4) in one go, which leaves the entry dirty although it is back at its value.
    pub absorption_version: u32,
    /// Counts the changes of `health` (synced data 6, `LivingEntity.setHealth`): a health that went down and came back to the value the
    /// entry holds within a tick (a burn and the peaceful regeneration) leaves the entry dirty, so the tracker sends it all the same.
    pub health_version: u32,
    /// A villager.
    pub is_villager: bool,
    /// An iron golem (its collisions with monsters pick an attack target; kept in `push_attack_target`).
    pub is_iron_golem: bool,
    pub push_attack_target: Option<u64>,
    /// `VillagerEntity.village` / `IronGolemEntity.village` (an arena index; kept by the village lookup of their AI tick).
    pub village: Option<usize>,
    /// `IronGolemEntity.isPlayerCreated()` (synced data 16 bit 1).
    pub golem_player_created: bool,
    pub sit_enabled: bool,
    /// `getStuckArrows()` (synced data 9, a byte) and `arrowDespawnTimer`.
    pub stuck_arrows: i32,
    pub arrow_despawn_timer: i32,
    pub player_hit_timer: i32,
    pub attacking_player: Option<u64>,
    /// `getHurtSound()` / `getDeathSound()` (None: no sound, the pitch is still drawn), `getSoundVolume()`, the
    /// factor on `getSoundPitch()` (bats 0.95).
    pub hurt_sound: Option<&'static str>,
    pub death_sound: Option<&'static str>,
    pub sound_volume: f32,
    pub sound_pitch_factor: f32,
    /// `isBaby()` (a passive entity's age below 0; kept here for the sound pitch, drops and experience).
    pub baby: bool,
    /// `getXpDrop(player)`: 0 none, -1 an animal's (`1 + World.random.nextInt(3)`), else the monster's base.
    pub xp_drop: i32,
    pub damaged_timer: i32,
    pub invulnerable_timer: i32,
    pub attack_animation_progress: f32,
    pub last_attack_animation_progress: f32,
    /// `armSwinging`, `armSwingingTicks` of a mob (a monster holding an item swings when it attacks).
    pub arm_swinging: bool,
    pub arm_swinging_ticks: i32,
    pub walk_animation_speed: f32,
    pub last_walk_animation_speed: f32,
    pub walk_animation_progress: f32,
    pub walk_progress: f32,
    pub last_walk_progress: f32,
    pub total_walk_distance: f32,
    pub last_total_walk_distance: f32,
    pub jumping: bool,
    /// A player with `abilities.invulnerable` (`PlayerEntity.damage` refuses everything but the void); set by the player's tick.
    pub damage_immune: bool,
    pub jumping_cooldown: i32,
    /// A magma cube's size (0: not one): `MagmaCubeEntity.jump()` sets `velocityY = 0.42F + size * 0.1F`.
    pub magma_jump_size: i32,
    /// `FlyingMobEntity` (a ghast): its own `moveRelative`, no fall damage.
    pub flying_mob: bool,
    /// A wither skeleton (`SkeletonEntity.getType() == 1`): its hits add the wither effect.
    pub wither_attack: bool,
    pub sideways_speed: f32,
    pub forward_speed: f32,
    pub rotation_speed: f32,
    /// `speed` (the AI's movement speed; 0 until a movement control sets it).
    pub speed: f32,
    pub speed_in_air: f32,
    pub far_from_player_ticks: i32,
    pub last_damage_taken: f32,
    pub prev_health: f32,
    pub damaged_time: i32,
    pub damaged_swing_dir: f32,
    pub absorption: f32,
    /// `statusEffects` (a `HashMap<Integer, StatusEffectInstance>`: Java iteration order), `effectsChanged` (starts true),
    /// and synced data 7 (the particle colour) and 8 (ambient).
    pub effects: mc_jvm::hash_map::JavaHashMap<EffectInstance, i32>,
    pub effects_changed: bool,
    pub potion_color: i32,
    pub potion_ambient: bool,
    pub dead: bool,
    pub death_ticks: i32,
    pub loot: Loot,
    /// `takeFallDamage` hurts (not a chicken's).
    pub fall_damage: bool,
    /// `AnimalEntity.takeDamage` was called by a fall that hurts (not invulnerable): the animal's tick resets its love, flee
    /// cooldown and walk target (`World::animal_fall_reset`).
    pub animal_fall_hit: bool,
    /// `getArmorProtection` (a zombie's natural 2).
    pub armor: i32,
    /// A creeper's `fuse` (its fall damage adds to it).
    pub creeper_fuse: Option<i32>,
    /// `CreeperEntity.lastFuse`: the fuse of the tick before (copied in at the top of `tick`, the renderer interpolates from it).
    pub creeper_last_fuse: i32,
    /// A creeper's synced data 16: the fuse direction (-1 burns down, 1 burns up).
    pub creeper_dir: i32,
    /// `aiEnabled()`: the goal-selector AI (true) or the old `aiTick` AI (spiders).
    pub ai_enabled: bool,
    /// The `followRange` attribute's base and modifiers (the navigation uses the computed value), the zombie's
    /// reinforcement chance, the attack damage base (monsters), what `MobEntity` keeps for NBT.
    pub follow_base: f64,
    pub follow_mods: Held<ModList>,
    /// The movement-speed attribute's modifiers (the sprinting boost) and whether the attribute changed since the
    /// tracker last sent it (`ServerAttributeContainer`'s changed set).
    pub speed_mods: Held<ModList>,
    pub speed_dirty: bool,
    /// The maximum health attribute changed since the tracker last sent it (a wolf being tamed).
    pub max_health_dirty: bool,
    /// `WitchEntity`: damage from itself is 0 and magic damage 0.15 times (`getDamageAfterEffectsAndEnchantments`); the two
    /// flags describe the damage being taken (set by its source, cleared when it is applied).
    pub is_witch: bool,
    pub damage_magic: bool,
    /// `DamageTracker` of a mob: the records (the attacker - entity id, whether a player - and the damage taken), the tick of the last
    /// one, `takingDamage` and `inCombatWithMob`. Only `getInitialAttacker` (the kill score of `die`) is read.
    pub damage_records: Vec<(Option<(u64, bool)>, f32)>,
    pub damage_last_time: i32,
    pub damage_taking: bool,
    pub damage_in_combat: bool,
    /// The kind of the damage source a mob is about to take (set by the caller, taken when the damage is applied: D197).
    pub damage_flags: DamageFlags,
    /// A player's highest fire protection level among the armour, set by the player code before the move (the player's
    /// armour is not in `equipment`; used when `hazard_ops` is `Some`).
    pub fire_protection: i32,
    /// `OcelotEntity.takeDamage` stops the sitting (like a wolf's).
    pub is_ocelot: bool,
    /// `Entities.getId` of the mob (`bp_more_stats`: the per-mob kill counters); 0 for a player and anything that is no mob.
    pub mob_type: i32,
    /// The maximum health attribute's base when it has modifiers (a leader zombie's "Leader zombie bonus"), and those
    /// modifiers; `max_health` is the computed value.
    pub health_base: Option<f64>,
    pub health_mods: Held<ModList>,
    /// The base of the `zombie.spawnReinforcements` attribute and its modifiers (the leader bonus, the reinforcement charges).
    pub reinforcements: f64,
    /// The zombie's `(attackTarget, walkTarget)` as its AI left them this tick (the mob fields live outside this struct while the
    /// move runs): what `ZombieEntity.takeDamage` reads when a fall, a fire or the like hurts it.
    pub view_attack_target: Option<u64>,
    pub view_walk_target: Option<u64>,
    pub reinforce_mods: Held<ModList>,
    pub attack_damage: Option<f64>,
    /// The attack damage modifiers of the held tool or weapon (a mob's `LivingEntity.tick` equipment sync applies them).
    pub attack_mods: Held<ModList>,
    pub pickup_loot: bool,
    /// The `KNOCKBACK_RESISTANCE` attribute's value (a zombie's spawn bonus) and its modifiers.
    pub kb_resist: f64,
    /// `generic.knockbackResistance`'s base value (0 unless a save file says otherwise).
    pub kb_base: f64,
    pub kb_mods: Held<ModList>,
    pub custom_name: mc_jvm::JString,
    pub custom_name_visible: bool,
    /// The content-pack entity variant this mob is (ST-5): the tag stays on a mob whose pack is gone (then inert, see `variants`).
    pub variant: Option<std::sync::Arc<crate::variants::VariantTag>>,
    /// VOX-CLERIC-SUMMON: a spectral minion a master cleric conjured (not a real monster: no drops, no XP, no daylight burning, no mob cap, never saved; the clients
    /// draw it tinted). Set before the mob is added to the world; `world/vox/summon.rs`.
    pub minion: bool,
    /// `MobEntity.leashed` and `leashHolder` (an entity id, its network id for the packets, and what `writeCustomNbt` saves of
    /// it), the `Leash` tag a loaded mob still has to resolve (`leashNbt`), and `PathFinderMobEntity.leechedNavigation`.
    pub leashed: bool,
    pub leash_holder: Option<u64>,
    pub leash_holder_nid: i32,
    pub leash_tag: Option<LeashTag>,
    pub leash_nbt: Option<crate::nbt::NbtCompound>,
    pub leeched_navigation: bool,
    pub equipment: [Option<crate::item::ItemStack>; 5],
    /// `LivingEntity.itemsInHands` of a mob: the equipment as the trackers last saw it (players keep theirs in
    /// `PlayerEntity.last_equipment`, with the attack modifiers).
    pub last_equipment: [Option<crate::item::ItemStack>; 5],
    pub drop_chances: [f32; 5],
    /// `canDespawn()` (animals never, monsters and water mobs yes) and `persistent`.
    pub can_despawn: bool,
    pub persistent: bool,
    /// Spiders: `isClimbing()` is the climbing-wall flag (set from `collidingHorizontally` after each tick).
    pub climbs_walls: bool,
    pub climbing_wall: bool,
    /// `WaterMobEntity`/`SquidEntity`: breathes under water, drowns out of it, `isInWater()` is a liquid-drag query, moves
    /// by its own velocity.
    pub water_mob: bool,
    /// `getAmbientSound()` is not null (creepers and squids have none: no pitch draws).
    pub has_ambient_sound: bool,
    /// Kind flags: `makesSteps`, `LivingEntity.checkFallDamage` not overridden away (bats), pushes others.
    pub makes_steps: bool,
    /// `playStepSound`: the kind's own sound (0.15, pitch 1), or None for the block's (`Entity.playStepSound`). Only
    /// mobs and players send it (`sends_sounds`; a player's to the others only).
    pub step_sound: Option<&'static str>,
    /// The volume of the kind's own step sound (0.15; an iron golem's 1.0).
    pub step_volume: f32,
    pub sends_sounds: bool,
    pub checks_fall: bool,
    /// The client's own player: `Entity.move` runs `LivingEntity.checkFallDamage`'s accounting (the water check, the fall distance) as the original does,
    /// before the block collisions (a cobweb resets the distance after it); the landing's sounds are played by the game afterwards (`landed_fall`).
    pub client_fall: bool,
    /// `PlayerEntity.sleeping` (players only): `isDead()` for the movement input, and no suffocation.
    pub sleeping: bool,
    pub pushes: bool,
    /// The `MOVEMENT_SPEED` attribute (the new AI multiplies the movement control's speed by it).
    pub movement_speed: f64,
    /// `getAmbientSoundInterval`.
    pub ambient_interval: i32,
    /// The constructor's two `Math.random()` fields (render only).
    pub math_field_1: f32,
    pub math_field_2: f32,
    pub random: mc_jvm::JavaRandom,
    /// A player's hazards met while moving (`Entity.move`'s cactus and fire, its fizz): the entity code has no
    /// `PlayerEntity` to take damage with, so they wait here (in order) for the player code to drain; `None` for a mob.
    pub hazard_ops: Option<Vec<HazardOp>>,
}

#[allow(clippy::clone_on_copy)]
impl Clone for LivingBase {
    fn clone(&self) -> Self {
        Self {
            health: self.health.clone(),
            max_health: self.max_health.clone(),
            pitch: self.pitch.clone(),
            last_pitch: self.last_pitch.clone(),
            last_yaw: self.last_yaw.clone(),
            head_yaw: self.head_yaw.clone(),
            last_head_yaw: self.last_head_yaw.clone(),
            body_yaw: self.body_yaw.clone(),
            last_body_yaw: self.last_body_yaw.clone(),
            last_x: self.last_x.clone(),
            last_y: self.last_y.clone(),
            last_z: self.last_z.clone(),
            in_water: self.in_water.clone(),
            breath: self.breath.clone(),
            tilt: self.tilt.clone(),
            last_tilt: self.last_tilt.clone(),
            attack_timer: self.attack_timer.clone(),
            attacker: self.attacker.clone(),
            last_attacked_time: self.last_attacked_time.clone(),
            last_attacked_mob: self.last_attacked_mob.clone(),
            last_attack_time: self.last_attack_time.clone(),
            horse: self.horse.clone(),
            dragon: self.dragon.clone(),
            wither: self.wither.clone(),
            movement_blocked: self.movement_blocked.clone(),
            eye_factor: self.eye_factor.clone(),
            is_wolf: self.is_wolf.clone(),
            is_enderman: self.is_enderman.clone(),
            is_bat: self.is_bat.clone(),
            bat_woken: self.bat_woken.clone(),
            ender_angry: self.ender_angry.clone(),
            ender_angry_version: self.ender_angry_version.clone(),
            absorption_version: self.absorption_version.clone(),
            health_version: self.health_version.clone(),
            is_villager: self.is_villager.clone(),
            is_iron_golem: self.is_iron_golem.clone(),
            push_attack_target: self.push_attack_target.clone(),
            village: self.village.clone(),
            golem_player_created: self.golem_player_created.clone(),
            sit_enabled: self.sit_enabled.clone(),
            stuck_arrows: self.stuck_arrows.clone(),
            arrow_despawn_timer: self.arrow_despawn_timer.clone(),
            player_hit_timer: self.player_hit_timer.clone(),
            attacking_player: self.attacking_player.clone(),
            hurt_sound: self.hurt_sound.clone(),
            death_sound: self.death_sound.clone(),
            sound_volume: self.sound_volume.clone(),
            sound_pitch_factor: self.sound_pitch_factor.clone(),
            baby: self.baby.clone(),
            xp_drop: self.xp_drop.clone(),
            damaged_timer: self.damaged_timer.clone(),
            invulnerable_timer: self.invulnerable_timer.clone(),
            attack_animation_progress: self.attack_animation_progress.clone(),
            last_attack_animation_progress: self.last_attack_animation_progress.clone(),
            arm_swinging: self.arm_swinging.clone(),
            arm_swinging_ticks: self.arm_swinging_ticks.clone(),
            walk_animation_speed: self.walk_animation_speed.clone(),
            last_walk_animation_speed: self.last_walk_animation_speed.clone(),
            walk_animation_progress: self.walk_animation_progress.clone(),
            walk_progress: self.walk_progress.clone(),
            last_walk_progress: self.last_walk_progress.clone(),
            total_walk_distance: self.total_walk_distance.clone(),
            last_total_walk_distance: self.last_total_walk_distance.clone(),
            jumping: self.jumping.clone(),
            damage_immune: self.damage_immune.clone(),
            jumping_cooldown: self.jumping_cooldown.clone(),
            magma_jump_size: self.magma_jump_size.clone(),
            flying_mob: self.flying_mob.clone(),
            wither_attack: self.wither_attack.clone(),
            sideways_speed: self.sideways_speed.clone(),
            forward_speed: self.forward_speed.clone(),
            rotation_speed: self.rotation_speed.clone(),
            speed: self.speed.clone(),
            speed_in_air: self.speed_in_air.clone(),
            far_from_player_ticks: self.far_from_player_ticks.clone(),
            last_damage_taken: self.last_damage_taken.clone(),
            prev_health: self.prev_health.clone(),
            damaged_time: self.damaged_time.clone(),
            damaged_swing_dir: self.damaged_swing_dir.clone(),
            absorption: self.absorption.clone(),
            effects: self.effects.clone(),
            effects_changed: self.effects_changed.clone(),
            potion_color: self.potion_color.clone(),
            potion_ambient: self.potion_ambient.clone(),
            dead: self.dead.clone(),
            death_ticks: self.death_ticks.clone(),
            loot: self.loot.clone(),
            fall_damage: self.fall_damage.clone(),
            animal_fall_hit: self.animal_fall_hit.clone(),
            armor: self.armor.clone(),
            creeper_fuse: self.creeper_fuse.clone(),
            creeper_last_fuse: self.creeper_last_fuse.clone(),
            creeper_dir: self.creeper_dir.clone(),
            ai_enabled: self.ai_enabled.clone(),
            follow_base: self.follow_base.clone(),
            follow_mods: self.follow_mods.clone(),
            speed_mods: self.speed_mods.clone(),
            speed_dirty: self.speed_dirty.clone(),
            max_health_dirty: self.max_health_dirty.clone(),
            is_witch: self.is_witch.clone(),
            damage_magic: self.damage_magic.clone(),
            damage_records: self.damage_records.clone(),
            damage_last_time: self.damage_last_time.clone(),
            damage_taking: self.damage_taking.clone(),
            damage_in_combat: self.damage_in_combat.clone(),
            damage_flags: self.damage_flags.clone(),
            fire_protection: self.fire_protection.clone(),
            is_ocelot: self.is_ocelot.clone(),
            mob_type: self.mob_type,
            health_base: self.health_base.clone(),
            health_mods: self.health_mods.clone(),
            reinforcements: self.reinforcements.clone(),
            view_attack_target: self.view_attack_target.clone(),
            view_walk_target: self.view_walk_target.clone(),
            reinforce_mods: self.reinforce_mods.clone(),
            attack_damage: self.attack_damage.clone(),
            attack_mods: self.attack_mods.clone(),
            pickup_loot: self.pickup_loot.clone(),
            kb_resist: self.kb_resist.clone(),
            kb_base: self.kb_base.clone(),
            kb_mods: self.kb_mods.clone(),
            custom_name: self.custom_name.clone(),
            custom_name_visible: self.custom_name_visible.clone(),
            variant: self.variant.clone(),
            minion: self.minion,
            leashed: self.leashed.clone(),
            leash_holder: self.leash_holder.clone(),
            leash_holder_nid: self.leash_holder_nid.clone(),
            leash_tag: self.leash_tag.clone(),
            leash_nbt: self.leash_nbt.clone(),
            leeched_navigation: self.leeched_navigation.clone(),
            equipment: self.equipment.clone(),
            last_equipment: self.last_equipment.clone(),
            drop_chances: self.drop_chances.clone(),
            can_despawn: self.can_despawn.clone(),
            persistent: self.persistent.clone(),
            climbs_walls: self.climbs_walls.clone(),
            climbing_wall: self.climbing_wall.clone(),
            water_mob: self.water_mob.clone(),
            has_ambient_sound: self.has_ambient_sound.clone(),
            makes_steps: self.makes_steps.clone(),
            step_sound: self.step_sound.clone(),
            step_volume: self.step_volume.clone(),
            sends_sounds: self.sends_sounds.clone(),
            checks_fall: self.checks_fall.clone(),
            client_fall: self.client_fall.clone(),
            sleeping: self.sleeping.clone(),
            pushes: self.pushes.clone(),
            movement_speed: self.movement_speed.clone(),
            ambient_interval: self.ambient_interval.clone(),
            math_field_1: self.math_field_1.clone(),
            math_field_2: self.math_field_2.clone(),
            random: self.random.clone(),
            hazard_ops: self.hazard_ops.clone(),
        }
    }

    /// Field by field, so the buffers `self` holds are reused (the entity tick keeps a scratch copy: `World::tick_entity_with`).
    fn clone_from(&mut self, source: &Self) {
        self.clone_light(source);
        self.clone_heavy(source);
    }
}

/// `dst.clone_from(src)` for the five equipment slots: the same values, but an empty slot against an empty slot (the commonest pair by far, once per slot of
/// every mob every tick) is not touched, and a stack that is still a stack is overwritten field by field (its tag cloned in place) instead of cloned whole.
#[inline]
fn clone_stack_slots(dst: &mut [Option<crate::item::ItemStack>; 5], src: &[Option<crate::item::ItemStack>; 5]) {
    for (d, s) in dst.iter_mut().zip(src.iter()) {
        match (d, s) {
            (None, None) => {}
            (Some(a), Some(b)) => {
                a.id = b.id;
                a.size = b.size;
                a.metadata = b.metadata;
                a.nbt.clone_from(&b.nbt);
            }
            (d, s) => *d = s.clone(),
        }
    }
}

impl LivingBase {
    /// Every field but the attribute modifier lists (`Held`), field by field so the buffers `self` holds are reused.
    pub fn clone_light(&mut self, source: &Self) {
        // (every field named, so a new one is a compile error here)
        let LivingBase {
            health: _,
            max_health: _,
            pitch: _,
            last_pitch: _,
            last_yaw: _,
            head_yaw: _,
            last_head_yaw: _,
            body_yaw: _,
            last_body_yaw: _,
            last_x: _,
            last_y: _,
            last_z: _,
            in_water: _,
            breath: _,
            tilt: _,
            last_tilt: _,
            attack_timer: _,
            attacker: _,
            last_attacked_time: _,
            last_attacked_mob: _,
            last_attack_time: _,
            horse: _,
            dragon: _,
            wither: _,
            movement_blocked: _,
            eye_factor: _,
            is_wolf: _,
            is_enderman: _,
            is_bat: _,
            bat_woken: _,
            ender_angry: _,
            ender_angry_version: _,
            absorption_version: _,
            health_version: _,
            is_villager: _,
            is_iron_golem: _,
            push_attack_target: _,
            village: _,
            golem_player_created: _,
            sit_enabled: _,
            stuck_arrows: _,
            arrow_despawn_timer: _,
            player_hit_timer: _,
            attacking_player: _,
            hurt_sound: _,
            death_sound: _,
            sound_volume: _,
            sound_pitch_factor: _,
            baby: _,
            xp_drop: _,
            damaged_timer: _,
            invulnerable_timer: _,
            attack_animation_progress: _,
            last_attack_animation_progress: _,
            arm_swinging: _,
            arm_swinging_ticks: _,
            walk_animation_speed: _,
            last_walk_animation_speed: _,
            walk_animation_progress: _,
            walk_progress: _,
            last_walk_progress: _,
            total_walk_distance: _,
            last_total_walk_distance: _,
            jumping: _,
            damage_immune: _,
            jumping_cooldown: _,
            magma_jump_size: _,
            flying_mob: _,
            wither_attack: _,
            sideways_speed: _,
            forward_speed: _,
            rotation_speed: _,
            speed: _,
            speed_in_air: _,
            far_from_player_ticks: _,
            last_damage_taken: _,
            prev_health: _,
            damaged_time: _,
            damaged_swing_dir: _,
            absorption: _,
            effects: _,
            effects_changed: _,
            potion_color: _,
            potion_ambient: _,
            dead: _,
            death_ticks: _,
            loot: _,
            fall_damage: _,
            animal_fall_hit: _,
            armor: _,
            creeper_fuse: _,
            creeper_last_fuse: _,
            creeper_dir: _,
            ai_enabled: _,
            follow_base: _,
            follow_mods: _,
            speed_mods: _,
            speed_dirty: _,
            max_health_dirty: _,
            is_witch: _,
            damage_magic: _,
            damage_records: _,
            damage_last_time: _,
            damage_taking: _,
            damage_in_combat: _,
            damage_flags: _,
            fire_protection: _,
            is_ocelot: _,
            mob_type: _,
            health_base: _,
            health_mods: _,
            reinforcements: _,
            view_attack_target: _,
            view_walk_target: _,
            reinforce_mods: _,
            attack_damage: _,
            attack_mods: _,
            pickup_loot: _,
            kb_resist: _,
            kb_base: _,
            kb_mods: _,
            custom_name: _,
            custom_name_visible: _,
            variant: _,
            minion: _,
            leashed: _,
            leash_holder: _,
            leash_holder_nid: _,
            leash_tag: _,
            leash_nbt: _,
            leeched_navigation: _,
            equipment: _,
            last_equipment: _,
            drop_chances: _,
            can_despawn: _,
            persistent: _,
            climbs_walls: _,
            climbing_wall: _,
            water_mob: _,
            has_ambient_sound: _,
            makes_steps: _,
            step_sound: _,
            step_volume: _,
            sends_sounds: _,
            checks_fall: _,
            client_fall: _,
            sleeping: _,
            pushes: _,
            movement_speed: _,
            ambient_interval: _,
            math_field_1: _,
            math_field_2: _,
            random: _,
            hazard_ops: _,
        } = source;
        self.health.clone_from(&source.health);
        self.max_health.clone_from(&source.max_health);
        self.pitch.clone_from(&source.pitch);
        self.last_pitch.clone_from(&source.last_pitch);
        self.last_yaw.clone_from(&source.last_yaw);
        self.head_yaw.clone_from(&source.head_yaw);
        self.last_head_yaw.clone_from(&source.last_head_yaw);
        self.body_yaw.clone_from(&source.body_yaw);
        self.last_body_yaw.clone_from(&source.last_body_yaw);
        self.last_x.clone_from(&source.last_x);
        self.last_y.clone_from(&source.last_y);
        self.last_z.clone_from(&source.last_z);
        self.in_water.clone_from(&source.in_water);
        self.breath.clone_from(&source.breath);
        self.tilt.clone_from(&source.tilt);
        self.last_tilt.clone_from(&source.last_tilt);
        self.attack_timer.clone_from(&source.attack_timer);
        self.attacker.clone_from(&source.attacker);
        self.last_attacked_time.clone_from(&source.last_attacked_time);
        self.last_attacked_mob.clone_from(&source.last_attacked_mob);
        self.last_attack_time.clone_from(&source.last_attack_time);
        self.horse.clone_from(&source.horse);
        self.dragon.clone_from(&source.dragon);
        self.wither.clone_from(&source.wither);
        self.movement_blocked.clone_from(&source.movement_blocked);
        self.eye_factor.clone_from(&source.eye_factor);
        self.is_wolf.clone_from(&source.is_wolf);
        self.is_enderman.clone_from(&source.is_enderman);
        self.is_bat.clone_from(&source.is_bat);
        self.bat_woken.clone_from(&source.bat_woken);
        self.ender_angry.clone_from(&source.ender_angry);
        self.ender_angry_version.clone_from(&source.ender_angry_version);
        self.absorption_version.clone_from(&source.absorption_version);
        self.health_version.clone_from(&source.health_version);
        self.is_villager.clone_from(&source.is_villager);
        self.is_iron_golem.clone_from(&source.is_iron_golem);
        self.push_attack_target.clone_from(&source.push_attack_target);
        self.village.clone_from(&source.village);
        self.golem_player_created.clone_from(&source.golem_player_created);
        self.sit_enabled.clone_from(&source.sit_enabled);
        self.stuck_arrows.clone_from(&source.stuck_arrows);
        self.arrow_despawn_timer.clone_from(&source.arrow_despawn_timer);
        self.player_hit_timer.clone_from(&source.player_hit_timer);
        self.attacking_player.clone_from(&source.attacking_player);
        self.hurt_sound.clone_from(&source.hurt_sound);
        self.death_sound.clone_from(&source.death_sound);
        self.sound_volume.clone_from(&source.sound_volume);
        self.sound_pitch_factor.clone_from(&source.sound_pitch_factor);
        self.baby.clone_from(&source.baby);
        self.xp_drop.clone_from(&source.xp_drop);
        self.damaged_timer.clone_from(&source.damaged_timer);
        self.invulnerable_timer.clone_from(&source.invulnerable_timer);
        self.attack_animation_progress.clone_from(&source.attack_animation_progress);
        self.last_attack_animation_progress.clone_from(&source.last_attack_animation_progress);
        self.arm_swinging.clone_from(&source.arm_swinging);
        self.arm_swinging_ticks.clone_from(&source.arm_swinging_ticks);
        self.walk_animation_speed.clone_from(&source.walk_animation_speed);
        self.last_walk_animation_speed.clone_from(&source.last_walk_animation_speed);
        self.walk_animation_progress.clone_from(&source.walk_animation_progress);
        self.walk_progress.clone_from(&source.walk_progress);
        self.last_walk_progress.clone_from(&source.last_walk_progress);
        self.total_walk_distance.clone_from(&source.total_walk_distance);
        self.last_total_walk_distance.clone_from(&source.last_total_walk_distance);
        self.jumping.clone_from(&source.jumping);
        self.damage_immune.clone_from(&source.damage_immune);
        self.jumping_cooldown.clone_from(&source.jumping_cooldown);
        self.magma_jump_size.clone_from(&source.magma_jump_size);
        self.flying_mob.clone_from(&source.flying_mob);
        self.wither_attack.clone_from(&source.wither_attack);
        self.sideways_speed.clone_from(&source.sideways_speed);
        self.forward_speed.clone_from(&source.forward_speed);
        self.rotation_speed.clone_from(&source.rotation_speed);
        self.speed.clone_from(&source.speed);
        self.speed_in_air.clone_from(&source.speed_in_air);
        self.far_from_player_ticks.clone_from(&source.far_from_player_ticks);
        self.last_damage_taken.clone_from(&source.last_damage_taken);
        self.prev_health.clone_from(&source.prev_health);
        self.damaged_time.clone_from(&source.damaged_time);
        self.damaged_swing_dir.clone_from(&source.damaged_swing_dir);
        self.absorption.clone_from(&source.absorption);
        self.effects.clone_from(&source.effects);
        self.effects_changed.clone_from(&source.effects_changed);
        self.potion_color.clone_from(&source.potion_color);
        self.potion_ambient.clone_from(&source.potion_ambient);
        self.dead.clone_from(&source.dead);
        self.death_ticks.clone_from(&source.death_ticks);
        self.loot.clone_from(&source.loot);
        self.fall_damage.clone_from(&source.fall_damage);
        self.animal_fall_hit.clone_from(&source.animal_fall_hit);
        self.armor.clone_from(&source.armor);
        self.creeper_fuse.clone_from(&source.creeper_fuse);
        self.creeper_last_fuse.clone_from(&source.creeper_last_fuse);
        self.creeper_dir.clone_from(&source.creeper_dir);
        self.ai_enabled.clone_from(&source.ai_enabled);
        self.follow_base.clone_from(&source.follow_base);
        self.speed_dirty.clone_from(&source.speed_dirty);
        self.max_health_dirty.clone_from(&source.max_health_dirty);
        self.is_witch.clone_from(&source.is_witch);
        self.damage_magic.clone_from(&source.damage_magic);
        self.damage_records.clone_from(&source.damage_records);
        self.damage_last_time.clone_from(&source.damage_last_time);
        self.damage_taking.clone_from(&source.damage_taking);
        self.damage_in_combat.clone_from(&source.damage_in_combat);
        self.damage_flags.clone_from(&source.damage_flags);
        self.fire_protection.clone_from(&source.fire_protection);
        self.is_ocelot.clone_from(&source.is_ocelot);
        self.mob_type = source.mob_type;
        self.health_base.clone_from(&source.health_base);
        self.reinforcements.clone_from(&source.reinforcements);
        self.view_attack_target.clone_from(&source.view_attack_target);
        self.view_walk_target.clone_from(&source.view_walk_target);
        self.attack_damage.clone_from(&source.attack_damage);
        self.pickup_loot.clone_from(&source.pickup_loot);
        self.kb_resist.clone_from(&source.kb_resist);
        self.kb_base.clone_from(&source.kb_base);
        self.custom_name.clone_from(&source.custom_name);
        self.custom_name_visible.clone_from(&source.custom_name_visible);
        self.variant.clone_from(&source.variant);
        self.minion = source.minion;
        self.leashed.clone_from(&source.leashed);
        self.leash_holder.clone_from(&source.leash_holder);
        self.leash_holder_nid.clone_from(&source.leash_holder_nid);
        self.leash_tag.clone_from(&source.leash_tag);
        self.leash_nbt.clone_from(&source.leash_nbt);
        self.leeched_navigation.clone_from(&source.leeched_navigation);
        clone_stack_slots(&mut self.equipment, &source.equipment);
        clone_stack_slots(&mut self.last_equipment, &source.last_equipment);
        self.drop_chances.clone_from(&source.drop_chances);
        self.can_despawn.clone_from(&source.can_despawn);
        self.persistent.clone_from(&source.persistent);
        self.climbs_walls.clone_from(&source.climbs_walls);
        self.climbing_wall.clone_from(&source.climbing_wall);
        self.water_mob.clone_from(&source.water_mob);
        self.has_ambient_sound.clone_from(&source.has_ambient_sound);
        self.makes_steps.clone_from(&source.makes_steps);
        self.step_sound.clone_from(&source.step_sound);
        self.step_volume.clone_from(&source.step_volume);
        self.sends_sounds.clone_from(&source.sends_sounds);
        self.checks_fall.clone_from(&source.checks_fall);
        self.client_fall.clone_from(&source.client_fall);
        self.sleeping.clone_from(&source.sleeping);
        self.pushes.clone_from(&source.pushes);
        self.movement_speed.clone_from(&source.movement_speed);
        self.ambient_interval.clone_from(&source.ambient_interval);
        self.math_field_1.clone_from(&source.math_field_1);
        self.math_field_2.clone_from(&source.math_field_2);
        self.random.clone_from(&source.random);
        self.hazard_ops.clone_from(&source.hazard_ops);
    }

    /// The attribute modifier lists.
    pub fn clone_heavy(&mut self, source: &Self) {
        self.follow_mods.clone_from(&source.follow_mods);
        self.speed_mods.clone_from(&source.speed_mods);
        self.health_mods.clone_from(&source.health_mods);
        self.reinforce_mods.clone_from(&source.reinforce_mods);
        self.attack_mods.clone_from(&source.attack_mods);
        self.kb_mods.clone_from(&source.kb_mods);
    }

    /// The tick's working copy takes the attribute modifier lists of the entity in the map (see [`Held`]).
    pub fn exchange_heavy(&mut self, src: &mut Self) {
        self.follow_mods.exchange(&mut src.follow_mods);
        self.speed_mods.exchange(&mut src.speed_mods);
        self.health_mods.exchange(&mut src.health_mods);
        self.reinforce_mods.exchange(&mut src.reinforce_mods);
        self.attack_mods.exchange(&mut src.attack_mods);
        self.kb_mods.exchange(&mut src.kb_mods);
    }
}

impl LivingBase {
    /// The `generic.maxHealth` base to save and to send: the stored base while it still gives the maximum health the entity
    /// has (`health_base` is set when the attributes are read or a modifier is first put on; a mob that sets its maximum health
    /// directly - a slime's size, a foal - leaves it stale), else the maximum health itself.
    pub fn max_health_base(&self) -> f64 {
        match self.health_base {
            Some(b) if attribute_value(b, &self.health_mods) as f32 == self.max_health => b,
            _ => self.max_health as f64,
        }
    }

    /// `followRange.getAttributeValue()` (a `RangedEntityAttribute` 0 .. 2048): the navigation's search range and the target
    /// tasks' range, from the attribute's modifiers as they are now.
    pub fn follow_range(&self) -> f64 {
        compute_value(self.follow_base, &self.follow_mods).clamp(0.0, 2048.0)
    }

    /// `DamageTracker.recordDamage(source, originalHealth, damage)`: the old records go when the last damage is over 100 ticks ago (300
    /// in combat with a mob); the record, with the source's attacker (a living entity: an entity id, whether it is a player).
    pub fn record_damage(&mut self, ticks: i32, attacker: Option<(u64, bool)>, damage: f32) {
        let limit = if self.damage_in_combat { 300 } else { 100 };
        if self.damage_taking && ticks.wrapping_sub(self.damage_last_time) > limit {
            self.damage_records.clear();
            self.damage_taking = false;
            self.damage_in_combat = false;
        }
        self.damage_records.push((attacker, damage));
        self.damage_last_time = ticks;
        self.damage_taking = true;
        self.damage_in_combat |= attacker.is_some();
    }

    /// `DamageTracker.getInitialAttacker()`: the player who did the most damage in one hit, if that is at least a third of the
    /// largest hit of any living attacker, else that attacker.
    pub fn initial_attacker(&self) -> Option<u64> {
        let mut living: Option<(u64, f32)> = None;
        let mut player: Option<(u64, f32)> = None;
        for &(attacker, damage) in &self.damage_records {
            let Some((id, is_player)) = attacker else { continue };
            if is_player && player.is_none_or(|(_, d)| damage > d) {
                player = Some((id, damage));
            }
            if living.is_none_or(|(_, d)| damage > d) {
                living = Some((id, damage));
            }
        }
        let var3 = living.map_or(0.0f32, |l| l.1);
        let var4 = player.map_or(0.0f32, |p| p.1);
        match player {
            Some((id, _)) if var4 >= var3 / 3.0f32 => Some(id),
            _ => living.map(|l| l.0),
        }
    }

    /// `LivingEntity.setHealth` (the value already clamped): the watcher's entry 6 changes when the value differs from the one it holds.
    pub fn set_health(&mut self, v: f32) {
        if self.health != v {
            self.health_version += 1;
        }
        self.health = v;
    }

    /// `EndermanEntity.setAngry`: `syncedData.update(18, ...)`, which marks the entry dirty when the value changes.
    pub fn set_ender_angry(&mut self, v: bool) {
        if self.ender_angry != v {
            self.ender_angry = v;
            self.ender_angry_version += 1;
        }
    }

    /// The `zombie.spawnReinforcements` attribute's value (`RangedEntityAttribute` 0 .. 1).
    pub fn reinforcement_value(&self) -> f64 {
        let v = attribute_value(self.reinforcements, &self.reinforce_mods);
        if v > 1.0 {
            1.0
        } else {
            v
        }
    }

    /// `getMobType() == UNDEAD` (zombies, pigmen, skeletons, wither skeletons).
    pub fn is_undead(&self) -> bool {
        matches!(self.loot, Loot::Zombie | Loot::Pigman | Loot::Skeleton | Loot::WitherSkeleton | Loot::Wither)
    }

    /// The `ATTACK_DAMAGE` attribute's value (`computeValue`) of a monster.
    pub fn attack_damage_value(&self) -> Option<f64> {
        let d = self.attack_damage?;
        Some(attribute_value(d, &self.attack_mods))
    }

    /// The `MOVEMENT_SPEED` attribute's value (`computeValue`): the base plus the modifiers of operation 0, then
    /// operation 1 (times the base) and operation 2 (multiplying the total).
    pub fn speed_attribute(&self) -> f64 {
        compute_value(self.movement_speed, &self.speed_mods)
    }
}

/// One thing that happened to a player during `Entity.move`, in order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HazardOp {
    /// `CactusBlock.onEntityCollision`: `takeDamage(CACTUS, 1)`.
    Cactus,
    /// `takeFireDamage(1)`: `takeDamage(FIRE, 1)`.
    Fire,
    /// A burning entity put out by water or rain: the fizz sound.
    Fizz,
    /// `PortalBlock.onEntityCollision`: `onPortalCollision()` (needs the `lastX` / `lastZ` the entity code has).
    Portal,
    /// `EndPortalBlock.onEntityCollision` of an entity that is not a player: `changeDimension(1)`.
    EndPortal,
}

/// One `DamageRecord` of the `DamageTracker`: the source, when, the health before, the damage, where a fall started
/// (`ladder`, `vines`, `water`), the fall distance, and the attacker's display name if the source has one.
#[derive(Clone, Debug)]
pub struct DamageRecord {
    pub source: crate::world::mining::PlayerDamage,
    pub time: i32,
    pub health: f32,
    pub damage: f32,
    pub fall_location: Option<&'static str>,
    pub fall_distance: f32,
    /// `source.getAttacker()`: its display name, whether it is living, whether it is a player.
    pub attacker: Option<(&'static str, bool, bool)>,
    /// `source.getAttacker()`'s entity id.
    pub attacker_id: Option<u64>,
}

/// `DamageTracker` of a player.
#[derive(Clone, Debug, Default)]
pub struct DamageTracker {
    pub records: Vec<DamageRecord>,
    pub last_damage_time: i32,
    pub in_combat_with_mob: bool,
    pub taking_damage: bool,
    pub next_fall_location: Option<&'static str>,
}

impl LivingBase {
    /// The fields after `new LivingEntity(world)`: full health, the yaw (also the head's) from `Math.random()`.
    pub fn new(max_health: f32, yaw: f32, math_field_1: f32, math_field_2: f32, seed: i64) -> Self {
        Self {
            health: max_health,
            max_health,
            pitch: 0.0,
            last_pitch: 0.0,
            last_yaw: 0.0,
            head_yaw: yaw,
            last_head_yaw: 0.0,
            body_yaw: 0.0,
            last_body_yaw: 0.0,
            last_x: 0.0,
            last_y: 0.0,
            last_z: 0.0,
            in_water: false,
            breath: 300,
            tilt: 0.0,
            last_tilt: 0.0,
            attack_timer: 0,
            attacker: None,
            last_attacked_time: 0,
            last_attacked_mob: None,
            last_attack_time: 0,
            horse: None,
            dragon: None,
            wither: None,
            movement_blocked: false,
            eye_factor: 0.85f32,
            is_wolf: false,
            is_enderman: false,
            is_bat: false,
            bat_woken: false,
            ender_angry: false,
            ender_angry_version: 0,
            absorption_version: 0,
            health_version: 0,
            is_villager: false,
            is_iron_golem: false,
            push_attack_target: None,
            village: None,
            golem_player_created: false,
            sit_enabled: false,
            stuck_arrows: 0,
            arrow_despawn_timer: 0,
            player_hit_timer: 0,
            attacking_player: None,
            hurt_sound: Some("damage.hit"),
            death_sound: Some("damage.hit"),
            sound_volume: 1.0,
            sound_pitch_factor: 1.0,
            baby: false,
            xp_drop: 0,
            damaged_timer: 0,
            invulnerable_timer: 0,
            attack_animation_progress: 0.0,
            last_attack_animation_progress: 0.0,
            arm_swinging: false,
            arm_swinging_ticks: 0,
            walk_animation_speed: 0.0,
            last_walk_animation_speed: 0.0,
            walk_animation_progress: 0.0,
            walk_progress: 0.0,
            last_walk_progress: 0.0,
            total_walk_distance: 0.0,
            last_total_walk_distance: 0.0,
            jumping: false,
            damage_immune: false,
            jumping_cooldown: 0,
            magma_jump_size: 0,
            flying_mob: false,
            wither_attack: false,
            sideways_speed: 0.0,
            forward_speed: 0.0,
            rotation_speed: 0.0,
            speed: 0.0,
            speed_in_air: 0.02,
            far_from_player_ticks: 0,
            last_damage_taken: 0.0,
            prev_health: 0.0,
            damaged_time: 0,
            damaged_swing_dir: 0.0,
            absorption: 0.0,
            effects: mc_jvm::hash_map::JavaHashMap::new(),
            effects_changed: true,
            potion_color: 0,
            potion_ambient: false,
            dead: false,
            death_ticks: 0,
            loot: Loot::None,
            fall_damage: true,
            animal_fall_hit: false,
            armor: 0,
            creeper_fuse: None,
            creeper_last_fuse: 0,
            creeper_dir: -1,
            ai_enabled: true,
            follow_base: 16.0,
            follow_mods: ModList::new().into(),
            speed_mods: ModList::new().into(),
            speed_dirty: false,
            max_health_dirty: false,
            is_witch: false,
            damage_magic: false,
            damage_records: Vec::new(),
            damage_last_time: 0,
            damage_taking: false,
            damage_in_combat: false,
            damage_flags: DamageFlags::default(),
            fire_protection: 0,
            is_ocelot: false,
            mob_type: 0,
            health_base: None,
            health_mods: ModList::new().into(),
            kb_resist: 0.0,
            kb_base: 0.0,
            kb_mods: ModList::new().into(),
            reinforcements: 0.0,
            view_attack_target: None,
            view_walk_target: None,
            reinforce_mods: ModList::new().into(),
            attack_damage: None,
            attack_mods: ModList::new().into(),
            pickup_loot: false,
            custom_name: mc_jvm::JString::new(),
            custom_name_visible: false,
            variant: None,
            minion: false,
            leashed: false,
            leash_holder: None,
            leash_holder_nid: -1,
            leash_tag: None,
            leash_nbt: None,
            leeched_navigation: false,
            equipment: [None, None, None, None, None],
            last_equipment: [None, None, None, None, None],
            drop_chances: [0.085f32; 5],
            can_despawn: true,
            persistent: false,
            climbs_walls: false,
            climbing_wall: false,
            water_mob: false,
            has_ambient_sound: true,
            makes_steps: true,
            step_sound: None,
            step_volume: 0.15f32,
            sends_sounds: false,
            checks_fall: true,
            client_fall: false,
            sleeping: false,
            pushes: true,
            movement_speed: 0.7f32 as f64,
            ambient_interval: 80,
            math_field_1,
            math_field_2,
            hazard_ops: None,
            random: mc_jvm::JavaRandom::new(seed),
        }
    }

    /// `isAlive()`: not removed, health above 0.
    pub fn is_alive(&self, e: &EntityBase) -> bool {
        !e.removed && self.health > 0.0
    }

    /// `LivingEntity.getEyeHeight()`: 0.85 of the height.
    pub fn eye_height(&self, e: &EntityBase) -> f32 {
        e.height * self.eye_factor
    }
}

/// The `MobEntity` state a mob without goals uses: the ambient sound delay, the selectors' and navigation's tick
/// counters, the controls.
#[derive(Clone, Debug, Default)]
pub struct MobBase {
    pub ambient_sound_delay: i32,
    pub goal_selector_ticks: i32,
    pub target_selector_ticks: i32,
    pub navigation_ticks: i32,
    /// `MovementControl.moving`, `LookControl.active`, `JumpControl.active`.
    pub moving: bool,
    pub looking: bool,
    pub jump_active: bool,
    /// `BodyControl.lastHeadYaw`, `activeTicks`.
    pub body_last_head_yaw: f32,
    pub body_active_ticks: i32,
    /// `MobEntity.attackTarget` and `PathFinderMobEntity.walkTarget` (entity ids).
    pub attack_target: Option<u64>,
    pub walk_target: Option<u64>,
    /// `MobEntity.lookTarget` and `lookTimer` (the old AI looks at a player nearby).
    pub look_target: Option<u64>,
    pub look_timer: i32,
    /// DORMANT-MOBS: the stuck-mob state ([`Dormancy`]); inert unless `World::mob_perf` has `dormant`.
    pub dorm: Dormancy,
    /// DORMANT-MOBS / the crowd push cap: how many pushable entities overlapped this mob at its last push scan (saturating at 255).
    pub crowd: u8,
    /// DEEP-HUNT: ticks until the next search of a hunter towards a far or unseen target.
    pub hunt_cd: i32,
}

/// DORMANT-MOBS (SPX `dormant-mobs`): what a stuck mob remembers. A mob is asleep when the path memo answers its attack-target search the same
/// again ("no path", or the same path it cannot make progress on), it is crammed among other mobs, and none of the inputs below changed. An asleep mob
/// skips its target selector and goal selector (only the idle look goal runs, and a melee goal that is active still looks); see `world/dormant.rs`.
#[derive(Clone, Copy, Debug, Default)]
pub struct Dormancy {
    pub asleep: bool,
    /// The sleep rests on a path the melee goal follows but the crowd blocks (the goal stays active; only its look runs), not on "no path".
    pub chasing: bool,
    /// The path memo slot (`MemoKey::hash`) and the entry (its serial) the sleep rests on; it ends when that entry is replaced or its sections change.
    pub key_hash: u64,
    pub serial: u64,
    /// The mob's search start cell and the target's cell, as the memo key has them.
    pub cell: (i32, i32, i32),
    pub target_cell: (i32, i32, i32),
    pub target: u64,
    /// The health when it went to sleep (any change is damage).
    pub health: f32,
    /// `EntityBase::ticks` at which the full AI runs again as the safety re-check.
    pub recheck_at: i32,
}

/// `WitchEntity`'s own state: `drinkTimeLeft` and the synced "aggressive" (drinking) flag (data 21).
#[derive(Clone, Debug, Default)]
pub struct WitchState {
    pub drink_time_left: i32,
    pub aggressive: bool,
}

/// `BatEntity`: 0.5 x 0.9, 6 health; roosts under a solid block, else flies at a random hang position.
#[derive(Clone, Debug)]
pub struct BatEntity {
    pub base: EntityBase,
    pub living: LivingBase,
    pub mob: MobBase,
    /// Bit 1 of synced data 16.
    pub roosting: bool,
    /// The other bits of synced data 16 (`BatFlags`): the game only uses bit 0, a file can say more.
    pub extra_flags: i8,
    pub hang_pos: Option<(i32, i32, i32)>,
    /// Counts the changes of `roosting`: roosting and woken in one tick leaves the entry dirty, so the tracker sends it
    /// although it is back at its value.
    pub roost_version: u32,
}

/// `FireballEntity` (1 x 1) and `SmallFireballEntity` (0.3125 x 0.3125), both `ProjectileEntity`: accelerated along
/// `acceleration` (the aim plus 0.4 gaussian noise per axis, normalized to 0.1), drag 0.95 (0.8 in water), no gravity;
/// the shooter, the explosion power of a large one; its own Random (the constructor's gaussians).
#[derive(Clone, Debug)]
pub struct FireballEntity {
    pub base: EntityBase,
    pub small: bool,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub block: i32,
    pub in_ground: bool,
    pub in_block_ticks: i32,
    pub in_air_ticks: i32,
    pub in_water: bool,
    /// `shooter` (the entity's world id) and its network id (the add packet names it).
    pub shooter: Option<u64>,
    pub shooter_network_id: i32,
    pub accel: (f64, f64, f64),
    pub explosion_power: i32,
    pub random: mc_jvm::JavaRandom,
    /// A `WitherSkullEntity` (0.3125 x 0.3125, no collision) and its synced data 10 (`isCharged`).
    pub wither: bool,
    pub charged: bool,
}

impl FireballEntity {
    /// `new FireballEntity(world)` / `new SmallFireballEntity(world)` at the origin: `ProjectileEntity(world)` sets the size
    /// 1 x 1, the small one then 0.3125 x 0.3125.
    pub fn new(small: bool, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(1.0, 1.0);
        Self {
            base,
            small,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            block_x: -1,
            block_y: -1,
            block_z: -1,
            block: 0,
            in_ground: false,
            in_block_ticks: 0,
            in_air_ticks: 0,
            in_water: false,
            shooter: None,
            shooter_network_id: 0,
            accel: (0.0, 0.0, 0.0),
            explosion_power: 1,
            random: mc_jvm::JavaRandom::new(seed),
            wither: false,
            charged: false,
        }
    }
}

/// `EnderEyeEntity`: 0.25 x 0.25, flies from the thrower towards `target` for 80 ticks, then drops an eye of ender (4 times
/// in 5, `dropsItem`) or breaks; its own Random (the draw in `setTarget`, the particles' in `tick`).
#[derive(Clone, Debug)]
pub struct EnderEyeEntity {
    pub base: EntityBase,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub target: (f64, f64, f64),
    pub lifespan: i32,
    pub drops_item: bool,
    pub in_water: bool,
    pub random: mc_jvm::JavaRandom,
}

impl EnderEyeEntity {
    /// `new EnderEyeEntity(world, x, y, z)`: `setSize(0.25F, 0.25F)`, `setPosition`, `eyeHeight = 0`.
    pub fn new(x: f64, y: f64, z: f64, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        base.set_position(x, y, z);
        base.eye_height = 0.0;
        Self { base, pitch: 0.0, last_yaw: 0.0, last_pitch: 0.0, target: (0.0, 0.0, 0.0), lifespan: 0, drops_item: false, in_water: false, random: mc_jvm::JavaRandom::new(seed) }
    }
}

/// `EnderCrystalEntity`: 2 x 2 (its box starts at the position's y minus 1: `eyeHeight = height / 2`), burning fire where it
/// stands, exploding (power 6) when damaged.
#[derive(Clone, Debug)]
pub struct CrystalEntity {
    pub base: EntityBase,
    pub render_ticks: i32,
    pub explosion_countdown: i32,
    /// The synced data entry 8: registered inside `Entity.<init>`, before the field initializer ran (0), then `tick` updates it.
    pub data_countdown: i32,
}

impl CrystalEntity {
    /// `new EnderCrystalEntity(world)` at the origin: `blocksBuilding`, 2 x 2, `eyeHeight = 1`, countdown 5, `renderTicks`
    /// from the entity's Random (`nextInt(100000)`: the only draw it ever makes).
    pub fn new(seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(2.0, 2.0);
        base.eye_height = base.height / 2.0f32;
        base.blocks_building = true;
        let r = mc_jvm::JavaRandom::new(seed);
        let render_ticks = r.next_int_bounded(100000);
        Self { base, render_ticks, explosion_countdown: 5, data_countdown: 0 }
    }

    /// `setPositionAndAngles(x, y, z, yaw, 0)`: the position is the box's bottom plus the eye height (1).
    pub fn place(&mut self, x: f64, y: f64, z: f64, yaw: f32) {
        let y = y + self.base.eye_height as f64;
        self.base.yaw = yaw;
        self.base.set_position(x, y, z);
    }
}

/// `ArrowEntity`: 0.5 x 0.5, gravity 0.05, sticks in blocks, damage 2; its own Random (D69).
#[derive(Clone, Debug)]
pub struct ArrowEntity {
    pub base: EntityBase,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub block: i32,
    pub block_data: i32,
    pub in_ground: bool,
    pub pickup: i32,
    pub shake: i32,
    pub in_block_ticks: i32,
    pub in_air_ticks: i32,
    pub damage: f64,
    /// `punchLevel` (not saved): the knockback a living target takes.
    pub punch_level: i32,
    pub critical: bool,
    pub in_water: bool,
    /// `shooter` (the entity's world id) and its network id (the add packet names it); None: dispensed.
    pub shooter: Option<u64>,
    pub shooter_network_id: i32,
    pub random: mc_jvm::JavaRandom,
}

impl ArrowEntity {
    /// `new ArrowEntity(world, x, y, z)` with the entity's Random seed.
    pub fn new(x: f64, y: f64, z: f64, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.5, 0.5);
        base.set_position(x, y, z);
        base.eye_height = 0.0;
        Self {
            base,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            block_x: -1,
            block_y: -1,
            block_z: -1,
            block: 0,
            block_data: 0,
            in_ground: false,
            pickup: 0,
            shake: 0,
            in_block_ticks: 0,
            in_air_ticks: 0,
            damage: 2.0,
            punch_level: 0,
            critical: false,
            in_water: false,
            shooter: None,
            shooter_network_id: 0,
            random: mc_jvm::JavaRandom::new(seed),
        }
    }

    /// The aiming constructor's base: an arrow of the entity default size (0.6 x 1.8, no `setSize`) at the origin.
    pub fn new_unsized(seed: i64) -> Self {
        let mut a = Self::new(0.0, 0.0, 0.0, seed);
        a.base = EntityBase::new();
        a
    }

    /// `ArrowEntity.dispense(vx, vy, vz, force, variation)`: as the throwables', but each Gaussian gets a random sign
    /// (`nextGaussian() * (nextBoolean() ? -1 : 1)`).
    pub fn dispense(&mut self, mut vx: f64, mut vy: f64, mut vz: f64, force: f32, variation: f32) {
        let len = (vx * vx + vy * vy + vz * vz).sqrt() as f32;
        vx /= len as f64;
        vy /= len as f64;
        vz /= len as f64;
        let spread = |r: &mc_jvm::JavaRandom| {
            let g = r.next_gaussian();
            let sign = if r.next_boolean() { -1.0 } else { 1.0 };
            g * sign * 0.0075f32 as f64 * variation as f64
        };
        vx += spread(&self.random);
        vy += spread(&self.random);
        vz += spread(&self.random);
        vx *= force as f64;
        vy *= force as f64;
        vz *= force as f64;
        self.base.velocity_x = vx;
        self.base.velocity_y = vy;
        self.base.velocity_z = vz;
        let h = (vx * vx + vz * vz).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        self.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * 180.0 / pi_f) as f32;
        self.last_yaw = self.base.yaw;
        self.pitch = (mc_jvm::strict_trig::atan2(vy, h as f64) * 180.0 / pi_f) as f32;
        self.last_pitch = self.pitch;
        self.in_block_ticks = 0;
    }
}

/// The `ThrownEntity` classes ported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThrownKind {
    Snowball,
    Egg,
    EnderPearl,
    /// `PotionEntity` (gravity 0.05, power 0.5, start pitch offset -20); the potion's damage value is
    /// [`ThrownEntity::potion`].
    Potion,
    /// `ExperienceBottleEntity` (gravity 0.07, power 0.7, start pitch offset -20).
    XpBottle,
}

/// `ThrownEntity` (snowballs, eggs): 0.25 x 0.25, gravity 0.03, with its own Random (`Entity.random`, seeded by
/// construction order in the oracle, D69).
#[derive(Clone, Debug)]
pub struct ThrownEntity {
    pub base: EntityBase,
    pub kind: ThrownKind,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub in_block: i32,
    pub in_ground: bool,
    pub shake: i32,
    pub ticks_in_block: i32,
    pub ticks_in_air: i32,
    pub in_water: bool,
    pub random: mc_jvm::JavaRandom,
    /// `thrower`: the entity id of the player that threw it (None when dispensed); `getThrower()`.
    pub thrower: Option<u64>,
    /// Thrown by a snow golem (`SnowGolemEntity.doRangedAttack`): the extension `snow-golem-damage` applies to it (false: a player's, a dispensed one).
    pub by_snow_golem: bool,
    /// `throwerName`: the thrower's name, set when it is saved (`writeCustomNbt`); empty when dispensed.
    pub thrower_name: String,
    /// A `PotionEntity`'s potion (the damage value of its `ItemStack`).
    pub potion: i32,
    /// The size of that `ItemStack` as it was made: a thrown potion holds the player's own stack (its size after the throw's
    /// decrement, none in creative), a dispensed one a copy of the dispenser's (before its decrement), a witch's a new one.
    /// (The stack's later size changes through the player's slot are not followed.)
    pub potion_count: i32,
    /// The id of that `ItemStack` (373 unless a file said another).
    pub potion_item: i32,
    /// The tag of that `ItemStack` (`CustomPotionEffects`, ...): `getPotionEffects(stack)` and the saved `Potion` compound read it.
    pub potion_nbt: Option<crate::nbt::NbtCompound>,
}

impl ThrownEntity {
    /// `new ThrownEntity(world, x, y, z)` with the entity's Random seed.
    pub fn new(kind: ThrownKind, x: f64, y: f64, z: f64, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        base.set_position(x, y, z);
        base.eye_height = 0.0;
        Self {
            base,
            kind,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            block_x: -1,
            block_y: -1,
            block_z: -1,
            in_block: 0,
            in_ground: false,
            shake: 0,
            ticks_in_block: 0,
            ticks_in_air: 0,
            in_water: false,
            random: mc_jvm::JavaRandom::new(seed),
            thrower: None,
            by_snow_golem: false,
            thrower_name: String::new(),
            potion: 0,
            potion_count: 1,
            potion_item: 373,
            potion_nbt: None,
        }
    }

    /// `ThrownEntity.getGravity()`.
    pub fn gravity(&self) -> f32 {
        match self.kind {
            ThrownKind::Potion => 0.05f32,
            ThrownKind::XpBottle => 0.07f32,
            _ => 0.03f32,
        }
    }

    /// `ThrownEntity.dispense(vx, vy, vz, force, variation)` (`setThrowableHeading`): normalized (float length), a
    /// Gaussian spread of 0.0075 x variation from the entity's Random, times the force; yaw and pitch from atan2.
    pub fn dispense(&mut self, mut vx: f64, mut vy: f64, mut vz: f64, force: f32, variation: f32) {
        let len = (vx * vx + vy * vy + vz * vz).sqrt() as f32;
        vx /= len as f64;
        vy /= len as f64;
        vz /= len as f64;
        // (gaussian * 0.0075F) * variation: left to right, as Java evaluates it
        vx += self.random.next_gaussian() * 0.0075f32 as f64 * variation as f64;
        vy += self.random.next_gaussian() * 0.0075f32 as f64 * variation as f64;
        vz += self.random.next_gaussian() * 0.0075f32 as f64 * variation as f64;
        vx *= force as f64;
        vy *= force as f64;
        vz *= force as f64;
        self.base.velocity_x = vx;
        self.base.velocity_y = vy;
        self.base.velocity_z = vz;
        let h = (vx * vx + vz * vz).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64; // Java: atan2(..) * 180.0 / (float) Math.PI, left to right
        self.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * 180.0 / pi_f) as f32;
        self.last_yaw = self.base.yaw;
        self.pitch = (mc_jvm::strict_trig::atan2(vy, h as f64) * 180.0 / pi_f) as f32;
        self.last_pitch = self.pitch;
        self.ticks_in_block = 0;
    }
}

/// `FishingBobberEntity`: 0.25 x 0.25, its own Random (`Entity.random`, seeded by construction order in the oracle, D69).
/// `block` / `block_*` are never set on the server (the bobber that hit a block stays in the air where it was).
#[derive(Clone, Debug)]
pub struct BobberEntity {
    pub base: EntityBase,
    pub pitch: f32,
    pub last_yaw: f32,
    pub last_pitch: f32,
    pub block_x: i32,
    pub block_y: i32,
    pub block_z: i32,
    pub block: i32,
    pub in_ground: bool,
    pub shake: i32,
    /// `thrower`: the entity id and network id of the player that cast it (the spawn packet names the network id).
    pub thrower: u64,
    pub thrower_network_id: i32,
    pub in_block_ticks: i32,
    pub in_air_ticks: i32,
    pub fish_travel_timer: i32,
    /// `hookedEntity`: the entity id.
    pub hooked_entity: Option<u64>,
    pub in_water: bool,
    pub random: mc_jvm::JavaRandom,
    /// A client's interpolation towards the server's last position packet (`lerpSteps`, `lerpX / Y / Z`, `lerpYaw`, `lerpPitch`) and
    /// the velocity packet's values (`lerpVelocityX / Y / Z`).
    pub lerp_steps: i32,
    pub lerp: (f64, f64, f64, f64, f64),
    pub lerp_velocity: (f64, f64, f64),
    /// `bp_fishing`: the modern hook's state (`crate::bp_ext::fishing`). `None` is 1.6.4's bobber.
    pub modern: Option<crate::bp_ext::fishing::ModernHook>,
}

impl BobberEntity {
    /// `new FishingBobberEntity(world)` at the origin: `setSize(0.25F, 0.25F)`; the Random takes the entity seed.
    pub fn new(thrower: u64, thrower_network_id: i32, seed: i64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        Self {
            base,
            pitch: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            block_x: -1,
            block_y: -1,
            block_z: -1,
            block: 0,
            in_ground: false,
            shake: 0,
            thrower,
            thrower_network_id,
            in_block_ticks: 0,
            in_air_ticks: 0,
            fish_travel_timer: 0,
            hooked_entity: None,
            in_water: false,
            random: mc_jvm::JavaRandom::new(seed),
            lerp_steps: 0,
            lerp: (0.0, 0.0, 0.0, 0.0, 0.0),
            lerp_velocity: (0.0, 0.0, 0.0),
            modern: None,
        }
    }

    /// `FishingBobberEntity.lerpPositionAndAngles(x, y, z, yaw, pitch, steps)`: the target and the steps, and the velocity the last
    /// velocity packet gave.
    pub fn lerp_position_and_angles(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32, steps: i32) {
        self.lerp = (x, y, z, yaw as f64, pitch as f64);
        self.lerp_steps = steps;
        (self.base.velocity_x, self.base.velocity_y, self.base.velocity_z) = self.lerp_velocity;
    }

    /// `FishingBobberEntity.lerpVelocity(vx, vy, vz)`.
    pub fn lerp_velocity(&mut self, vx: f64, vy: f64, vz: f64) {
        self.lerp_velocity = (vx, vy, vz);
        (self.base.velocity_x, self.base.velocity_y, self.base.velocity_z) = (vx, vy, vz);
    }

    /// `FishingBobberEntity.thrown(vx, vy, vz, scale, min)`: as [`ThrownEntity::dispense`] (normalized by a float length,
    /// `gaussian * 0.0075F * min` evaluated left to right, times the scale; yaw and pitch from atan2).
    pub fn thrown(&mut self, mut vx: f64, mut vy: f64, mut vz: f64, scale: f32, min: f32) {
        let len = (vx * vx + vy * vy + vz * vz).sqrt() as f32;
        vx /= len as f64;
        vy /= len as f64;
        vz /= len as f64;
        vx += self.random.next_gaussian() * 0.0075f32 as f64 * min as f64;
        vy += self.random.next_gaussian() * 0.0075f32 as f64 * min as f64;
        vz += self.random.next_gaussian() * 0.0075f32 as f64 * min as f64;
        vx *= scale as f64;
        vy *= scale as f64;
        vz *= scale as f64;
        self.base.velocity_x = vx;
        self.base.velocity_y = vy;
        self.base.velocity_z = vz;
        let h = (vx * vx + vz * vz).sqrt() as f32;
        let pi_f = (std::f64::consts::PI as f32) as f64;
        self.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * 180.0 / pi_f) as f32;
        self.last_yaw = self.base.yaw;
        self.pitch = (mc_jvm::strict_trig::atan2(vy, h as f64) * 180.0 / pi_f) as f32;
        self.last_pitch = self.pitch;
        self.in_block_ticks = 0;
    }
}

impl Entity {
    /// `Entity.blocksBuilding` of the kinds that set it: living entities (`LivingEntity`), falling blocks, primed TNT, minecarts,
    /// boats and ender crystals. The port has no field for it (items, orbs, arrows, bobbers, fireballs and thrown items leave it false).
    pub fn blocks_building(&self) -> bool {
        matches!(self, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::Minecart(_) | Entity::Boat(_) | Entity::Crystal(_))
    }

    pub fn base(&self) -> &EntityBase {
        match self {
            Entity::FallingBlock(f) => &f.base,
            Entity::Item(i) => &i.base,
            Entity::PrimedTnt(t) => &t.base,
            Entity::Firework(t) => &t.base,
            Entity::Thrown(t) => &t.base,
            Entity::Bobber(t) => &t.base,
            Entity::Arrow(a) => &a.base,
            Entity::Fireball(f) => &f.base,
            Entity::XpOrb(o) => &o.base,
            Entity::Bat(b) => &b.base,
            Entity::PathMob(c) => &c.base,
            Entity::Player(p) => &p.base,
            Entity::EnderEye(e) => &e.base,
            Entity::Crystal(c) => &c.base,
            Entity::Minecart(m) => &m.base,
            Entity::Boat(b) => &b.base,
            Entity::Hanging(h) => &h.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut EntityBase {
        match self {
            Entity::FallingBlock(f) => &mut f.base,
            Entity::Item(i) => &mut i.base,
            Entity::PrimedTnt(t) => &mut t.base,
            Entity::Firework(t) => &mut t.base,
            Entity::Thrown(t) => &mut t.base,
            Entity::Bobber(t) => &mut t.base,
            Entity::Arrow(a) => &mut a.base,
            Entity::Fireball(f) => &mut f.base,
            Entity::XpOrb(o) => &mut o.base,
            Entity::Bat(b) => &mut b.base,
            Entity::PathMob(c) => &mut c.base,
            Entity::Player(p) => &mut p.base,
            Entity::EnderEye(e) => &mut e.base,
            Entity::Crystal(c) => &mut c.base,
            Entity::Minecart(m) => &mut m.base,
            Entity::Boat(b) => &mut b.base,
            Entity::Hanging(h) => &mut h.base,
        }
    }

    /// `Entity.setPositionAndAngles(x, y, z, yaw, pitch)` for the kinds that change dimension: the position is `y` plus the
    /// entity's `yOffset` (`eye_height` here), the angles are the entity's own (an item has no pitch).
    pub fn place_at(&mut self, x: f64, y: f64, z: f64, yaw: f32, pitch: f32) {
        match self {
            Entity::PathMob(m) => crate::world::PortalSubject::place(&mut **m, x, y, z, yaw, pitch),
            Entity::Item(i) => crate::world::PortalSubject::place(i, x, y, z, yaw, 0.0),
            other => {
                let b = other.base_mut();
                b.yaw = yaw;
                let ey = y + b.eye_height as f64;
                b.set_position(x, ey, z);
                match other {
                    Entity::Thrown(t) => t.pitch = pitch,
                    Entity::Bobber(t) => t.pitch = pitch,
                    Entity::Arrow(a) => a.pitch = pitch,
                    Entity::Boat(b) => b.pitch = pitch,
                    Entity::Minecart(m) => m.pitch = pitch,
                    Entity::Firework(f) => f.pitch = pitch,
                    _ => {}
                }
            }
        }
    }

    /// `rotationPitch` of the kinds that have one (0 for the rest).
    pub fn pitch(&self) -> f32 {
        match self {
            Entity::PathMob(c) => c.living.pitch,
            Entity::Bat(b) => b.living.pitch,
            Entity::Arrow(a) => a.pitch,
            Entity::Fireball(f) => f.pitch,
            Entity::Thrown(t) => t.pitch,
            Entity::Bobber(t) => t.pitch,
            Entity::EnderEye(e) => e.pitch,
            Entity::Player(p) => p.living.pitch,
            Entity::Minecart(m) => m.pitch,
            Entity::Boat(b) => b.pitch,
            Entity::Firework(f) => f.pitch,
            _ => 0.0,
        }
    }

    /// `hasCollision()` (`canBeCollidedWith`): falling blocks and primed TNT while alive; items and throwables never.
    pub fn has_collision(&self) -> bool {
        match self {
            Entity::FallingBlock(f) => !f.base.removed,
            Entity::PrimedTnt(t) => !t.base.removed,
            Entity::Item(_) | Entity::Thrown(_) | Entity::Arrow(_) | Entity::XpOrb(_) | Entity::Firework(_) | Entity::Bobber(_) => false,
            // ProjectileEntity.hasCollision() is true, SmallFireballEntity's false
            Entity::Fireball(f) => !f.small && !f.wither,
            Entity::Bat(b) => !b.base.removed,
            // (EnderDragonEntity.hasCollision() is false: its parts' is true)
            Entity::PathMob(c) => !c.base.removed && c.kind != MobKind::EnderDragon,
            Entity::Player(p) => !p.base.removed,
            // EnderEyeEntity: Entity.hasCollision() is false; EnderCrystalEntity: true
            Entity::EnderEye(_) => false,
            Entity::Crystal(c) => !c.base.removed,
            Entity::Minecart(m) => !m.base.removed,
            Entity::Boat(b) => !b.base.removed,
            // DecorationEntity.hasCollision(): true
            Entity::Hanging(_) => true,
        }
    }

    /// `isPushable()`: living entities while alive, except bats; minecarts and boats always.
    pub fn is_pushable(&self) -> bool {
        match self {
            // (HorseBaseEntity.isPushable: nobody rides it)
            Entity::PathMob(c) => !c.base.removed && !(c.living.horse.is_some() && c.base.rider.is_some()) && !c.vox_asleep(),
            Entity::Player(p) => !p.base.removed,
            Entity::Minecart(_) | Entity::Boat(_) => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod mod_list_tests {
    use super::*;

    fn m(op: i32, id: (i64, i64)) -> AttrMod {
        AttrMod { name: mc_jvm::JString::from("t"), amount: 1.0, operation: op, id }
    }

    /// Two UUIDs of one bucket of a 16-table, the first above the second in a 32-table (`ScenarioAttrmod2.C12`).
    const X: (i64, i64) = (-4959479170494263828, 8125632086620913793);
    const Y: (i64, i64) = (-8748301281512856498, -2530919740621126636);

    fn ids(l: &ModList) -> Vec<(i64, i64)> {
        java_modifier_order(l).iter().map(|a| a.id).collect()
    }

    #[test]
    fn a_set_that_grew_keeps_its_table() {
        let mut fresh = ModList::new();
        fresh.push(m(0, X));
        fresh.push(m(0, Y));
        // a 16-table: one bucket, the put order
        assert_eq!(ids(&fresh), vec![X, Y]);
        let mut grown = ModList::new();
        for k in 0..13 {
            grown.push(m(0, (k + 100, 7)));
        }
        grown.retain(|_| false);
        grown.push(m(0, X));
        grown.push(m(0, Y));
        // 13 elements went in: a 32-table, Y's bucket below X's
        assert_eq!(ids(&grown), vec![Y, X]);
        // the peak is per operation: the set of the other operation is a 16-table
        let mut other = ModList::new();
        for k in 0..13 {
            other.push(m(0, (k + 100, 7)));
        }
        other.retain(|_| false);
        other.push(m(1, X));
        other.push(m(1, Y));
        assert_eq!(ids(&other), vec![X, Y]);
    }

    #[test]
    fn a_held_value_moves_to_the_working_copy_and_the_map_keeps_a_husk_that_cannot_be_read() {
        let mut map: Held<Vec<i32>> = Held::new(vec![1, 2, 3]);
        let mut working: Held<Vec<i32>> = Held::new(vec![9]);
        working.exchange(&mut map);
        assert_eq!(*working, vec![1, 2, 3]);
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| map.len()));
        assert!(read.is_err(), "a hollow value is not readable");
        let cloned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| map.clone()));
        assert!(cloned.is_err(), "a hollow value is not cloneable");
        assert_eq!(format!("{map:?}"), "Held(hollow)");
        // handing it back (what a panicking tick does) makes both sides whole again
        map.exchange(&mut working);
        assert_eq!(*map, vec![1, 2, 3]);
        assert!(std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| working.len())).is_err());
        // clone_from refills a husk
        working.clone_from(&map);
        assert_eq!(*working, vec![1, 2, 3]);
    }

    #[test]
    #[should_panic(expected = "handed over twice")]
    fn a_husk_cannot_be_handed_over_again() {
        let mut map: Held<i32> = Held::new(1);
        let mut a: Held<i32> = Held::new(2);
        let mut b: Held<i32> = Held::new(3);
        a.exchange(&mut map);
        b.exchange(&mut map);
    }
}
