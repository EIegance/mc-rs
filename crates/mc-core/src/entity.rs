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

/// The entities the port ticks.
#[derive(Clone, Debug)]
pub enum Entity {
    FallingBlock(FallingBlockEntity),
}

impl Entity {
    pub fn base(&self) -> &EntityBase {
        match self {
            Entity::FallingBlock(f) => &f.base,
        }
    }

    pub fn base_mut(&mut self) -> &mut EntityBase {
        match self {
            Entity::FallingBlock(f) => &mut f.base,
        }
    }
}
