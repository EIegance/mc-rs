//! Entities, bug-for-bug: so far `Box` (an axis-aligned box), the movement state `Entity.move` works on, and
//! `FallingBlockEntity`. The world side (collisions, `move`, ticking) is in `world::entities`.
//!
//! Java's float and double fields are kept as such: `width` / `height` / `eyeHeight` are `f32` and enter the
//! double positions through promotion exactly where vanilla's expressions promote them.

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
    pub fn grown(&self, dx: f64, dy: f64, dz: f64) -> Self {
        Self::new(self.min_x - dx, self.min_y - dy, self.min_z - dz, self.max_x + dx, self.max_y + dy, self.max_z + dz)
    }

    /// `clip(from, to)` (`calculateIntercept`): the nearest point where the segment meets a face of the box (faces in
    /// the order min x, max x, min y, max y, min z, max z; ties keep the earlier), or none.
    pub fn clip(&self, from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<(f64, f64, f64)> {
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
        let cands = [
            at(d0, from.0, self.min_x).filter(in_x),
            at(d0, from.0, self.max_x).filter(in_x),
            at(d1, from.1, self.min_y).filter(in_y),
            at(d1, from.1, self.max_y).filter(in_y),
            at(d2, from.2, self.min_z).filter(in_z),
            at(d2, from.2, self.max_z).filter(in_z),
        ];
        let dist = |p: &(f64, f64, f64)| (p.0 - from.0) * (p.0 - from.0) + (p.1 - from.1) * (p.1 - from.1) + (p.2 - from.2) * (p.2 - from.2);
        let mut best: Option<(f64, f64, f64)> = None;
        for c in cands.into_iter().flatten() {
            if best.is_none_or(|b| dist(&c) < dist(&b)) {
                best = Some(c);
            }
        }
        best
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
#[derive(Clone, Debug)]
pub struct EntityBase {
    /// Identity in the world (stands in for the Java object reference), assigned by `World::add_entity`.
    pub id: u64,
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
    pub velocity_x: f64,
    pub velocity_y: f64,
    pub velocity_z: f64,
    pub shape: Aabb,
    pub width: f32,
    pub height: f32,
    pub eye_height: f32,
    pub eye_height_sneak_offset: f32,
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
    pub removed: bool,
    /// `ticks` (`ticksExisted`).
    pub ticks: i32,
}

impl EntityBase {
    /// `new Entity(world)`: 0.6 x 1.8 at the origin, `immovable`, `safeOnFireTime` 1.
    pub fn new() -> Self {
        let mut e = Self {
            id: 0,
            yaw: 0.0,
            first_tick: true,
            in_chunk: false,
            chunk_x: 0,
            chunk_y: 0,
            chunk_z: 0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            velocity_x: 0.0,
            velocity_y: 0.0,
            velocity_z: 0.0,
            shape: Aabb::new(0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
            width: 0.6,
            height: 1.8,
            eye_height: 0.0,
            eye_height_sneak_offset: 0.0,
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
            removed: false,
            ticks: 0,
        };
        e.set_position(0.0, 0.0, 0.0);
        e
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
}

impl FallingBlockEntity {
    /// `new FallingBlockEntity(world, x, y, z, block, metadata)`: 0.98 x 0.98, eye height half of it.
    pub fn new(x: f64, y: f64, z: f64, block: i32, metadata: i32) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.98, 0.98);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        Self { base, block, metadata, falling_ticks: 0, dropping: true }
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
}

impl ItemEntity {
    /// `new ItemEntity(world, x, y, z, stack)`: 0.25 x 0.25, rising at 0.2; yaw and x / z velocity come from
    /// `Math.random` in vanilla and are set when it is added.
    pub fn new(x: f64, y: f64, z: f64, stack: crate::item::ItemStack) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.25, 0.25);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        base.velocity_y = 0.2f32 as f64;
        Self { base, stack, age: 0, pickup_delay: 0, health: 5, random: mc_jvm::JavaRandom::new(0) }
    }
}

/// `PrimedTntEntity`: 0.98 x 0.98, rising at 0.2, fuse 80; its x / z velocity (`Math.random` in vanilla) is set when
/// added.
#[derive(Clone, Debug)]
pub struct PrimedTntEntity {
    pub base: EntityBase,
    pub fuse: i32,
}

impl PrimedTntEntity {
    pub fn new(x: f64, y: f64, z: f64) -> Self {
        let mut base = EntityBase::new();
        base.set_size(0.98, 0.98);
        base.eye_height = base.height / 2.0;
        base.set_position(x, y, z);
        base.velocity_y = 0.2f32 as f64;
        Self { base, fuse: 80 }
    }
}

/// The entities the port ticks.
#[derive(Clone, Debug)]
pub enum Entity {
    FallingBlock(FallingBlockEntity),
    Item(ItemEntity),
    PrimedTnt(PrimedTntEntity),
    Thrown(ThrownEntity),
    Arrow(ArrowEntity),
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
    pub critical: bool,
    pub in_water: bool,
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
            critical: false,
            in_water: false,
            random: mc_jvm::JavaRandom::new(seed),
        }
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
        let deg = 180.0 / (std::f64::consts::PI as f32) as f64;
        self.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * deg) as f32;
        self.last_yaw = self.base.yaw;
        self.pitch = (mc_jvm::strict_trig::atan2(vy, h as f64) * deg) as f32;
        self.last_pitch = self.pitch;
        self.in_block_ticks = 0;
    }
}

/// The `ThrownEntity` classes ported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThrownKind {
    Snowball,
    Egg,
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
        let deg = 180.0 / (std::f64::consts::PI as f32) as f64;
        self.base.yaw = (mc_jvm::strict_trig::atan2(vx, vz) * deg) as f32;
        self.last_yaw = self.base.yaw;
        self.pitch = (mc_jvm::strict_trig::atan2(vy, h as f64) * deg) as f32;
        self.last_pitch = self.pitch;
        self.ticks_in_block = 0;
    }
}

impl Entity {
    pub fn base(&self) -> &EntityBase {
        match self {
            Entity::FallingBlock(f) => &f.base,
            Entity::Item(i) => &i.base,
            Entity::PrimedTnt(t) => &t.base,
            Entity::Thrown(t) => &t.base,
            Entity::Arrow(a) => &a.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut EntityBase {
        match self {
            Entity::FallingBlock(f) => &mut f.base,
            Entity::Item(i) => &mut i.base,
            Entity::PrimedTnt(t) => &mut t.base,
            Entity::Thrown(t) => &mut t.base,
            Entity::Arrow(a) => &mut a.base,
        }
    }

    /// `hasCollision()` (`canBeCollidedWith`): falling blocks and primed TNT while alive; items and throwables never.
    pub fn has_collision(&self) -> bool {
        match self {
            Entity::FallingBlock(f) => !f.base.removed,
            Entity::PrimedTnt(t) => !t.base.removed,
            Entity::Item(_) | Entity::Thrown(_) | Entity::Arrow(_) => false,
        }
    }
}
