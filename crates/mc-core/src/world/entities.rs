//! Entity ticking on the world (`World.tickEntities` / `tickEntity`, `ServerWorld`'s idle timeout), `Entity.move`
//! with block collisions (`World.getCollisions`, each block's `addCollisions` / `getCollisionShape`), and the ticking
//! entities ported so far (`FallingBlockEntity`), bug-for-bug.
//!
//! Not ported (panics): collision shapes whose bounds come from `updateShape` state (beds, chests, anvils, daylight
//! sensors) or other overrides not met yet (stairs, fences, doors, ...), entity collision boxes (boats, minecarts:
//! the oracle removes every generated entity before ticking), and blocks that react to entities in a way that can
//! change the world (pressure plates, tripwire, wooden buttons, detector rails, portals).

use super::*;
use crate::entity::{Aabb, Entity, EntityBase, FallingBlockEntity};
use crate::item::ItemStack;
use crate::math_helper::floor_d;

impl World {
    /// `World.addEntity` for a falling block (`FallingBlock.tryFall`): its chunk is loaded wherever this is called.
    pub(super) fn add_falling_block(&mut self, e: FallingBlockEntity) {
        self.entities.push(Entity::FallingBlock(e));
    }

    /// `ServerWorld.tickEntities`: with no players, entities stop ticking after 1200 idle calls; else
    /// `World.tickEntities` - the entities in list order (one removed is taken out where the loop reaches it), then
    /// the block entities' ticks (checked to change nothing, see [`World::check_block_entity_ticks`]).
    pub fn tick_entities(&mut self) {
        // with players: spawners spawn (World.random), ender chests queue block events - not ported
        assert!(self.players.is_empty(), "ticking entities with players present is not ported");
        let idle = self.idle_timeout;
        self.idle_timeout += 1;
        if idle >= 1200 {
            return;
        }
        let mut i = 0;
        while i < self.entities.len() {
            if !self.entities[i].base().removed {
                self.tick_entity(i);
            }
            if self.entities[i].base().removed {
                self.entities.remove(i);
            } else {
                i += 1;
            }
        }
        self.check_block_entity_ticks();
    }

    /// The block entities' ticks in `World.tickEntities`, for the kinds that exist so far, with no players: a chest's
    /// first tick (`updateShape`) reads its four neighbours - harmless where their chunks are loaded (else vanilla
    /// would generate them: refused); spawners do nothing without a player in range; a furnace without fuel or input
    /// does nothing; dispensers do not tick.
    fn check_block_entity_ticks(&self) {
        for (&(cx, cz), c) in self.chunks.iter() {
            for (pos, be) in c.block_entities.iter() {
                let (x, z) = (cx * 16 + pos.x, cz * 16 + pos.z);
                match be {
                    crate::block_entity::BlockEntity::Chest(_) => {
                        for (dx, dz) in [(-1, 0), (1, 0), (0, -1), (0, 1)] {
                            assert!(
                                self.is_chunk_loaded_at((x + dx) >> 4, (z + dz) >> 4),
                                "a chest's tick reading an unloaded chunk (vanilla generates it) is not ported"
                            );
                        }
                    }
                    crate::block_entity::BlockEntity::MobSpawner(_) | crate::block_entity::BlockEntity::Dispenser(_) => {}
                    crate::block_entity::BlockEntity::Furnace(f) => {
                        assert!(f.fuel_time == 0 && f.inventory[0].is_none(), "a burning or loaded furnace's tick is not ported");
                    }
                }
            }
        }
    }

    /// `World.tickEntity(entity, true)`: only where the 65x65 columns around it are loaded.
    fn tick_entity(&mut self, i: usize) {
        let b = self.entities[i].base();
        let (x, z) = (floor_d(b.x), floor_d(b.z));
        if !self.is_area_loaded_box(x - 32, 0, z - 32, x + 32, 0, z + 32) {
            return;
        }
        let mut e = self.entities[i].clone();
        e.base_mut().ticks += 1;
        match &mut e {
            Entity::FallingBlock(f) => self.falling_block_tick(f),
        }
        assert!(!(e.base().x.is_nan() || e.base().y.is_nan() || e.base().z.is_nan()), "an entity position became NaN");
        self.entities[i] = e;
    }

    /// `FallingBlockEntity.tick`: falls (gravity 0.04, drag 0.98); on its first tick the block it came from is removed
    /// (or the entity is, if that block changed); on landing it places the block (flags 3) where `canPlace` allows and
    /// it cannot fall further, else drops it as an item; after 100 ticks outside y 1..256, or 600 ticks, it drops.
    fn falling_block_tick(&mut self, f: &mut FallingBlockEntity) {
        if f.block == 0 {
            f.base.removed = true;
            return;
        }
        f.falling_ticks += 1;
        f.base.velocity_y -= 0.04f32 as f64;
        let (vx, vy, vz) = (f.base.velocity_x, f.base.velocity_y, f.base.velocity_z);
        self.move_entity(&mut f.base, vx, vy, vz, false);
        f.base.velocity_x *= 0.98f32 as f64;
        f.base.velocity_y *= 0.98f32 as f64;
        f.base.velocity_z *= 0.98f32 as f64;
        let x = floor_d(f.base.x);
        let y = floor_d(f.base.y);
        let z = floor_d(f.base.z);
        if f.falling_ticks == 1 {
            if self.get_block(x, y, z) != f.block {
                f.base.removed = true;
                return;
            }
            self.set_block_with_metadata(x, y, z, 0, 0, 3); // removeBlock
        }
        if f.base.on_ground {
            f.base.velocity_x *= 0.7f32 as f64;
            f.base.velocity_z *= 0.7f32 as f64;
            f.base.velocity_y *= -0.5;
            // MOVING_BLOCK (36): a piston's moving block is not ported (it never exists here)
            assert!(self.get_block(x, y, z) != 36, "a falling block landing in a moving piston block is not ported");
            f.base.removed = true;
            assert!(f.block == 12 || f.block == 13, "falling block {} landing (anvil / dragon egg) not ported", f.block);
            if self.falling_can_place(f.block, x, y, z)
                && !self.falling_can_fall_through(x, y - 1, z)
                && self.set_block_with_metadata(x, y, z, f.block, f.metadata, 3)
            {
                // FallingBlock.onTickFallingBlockEntity: nothing for sand and gravel; no block entity data
            } else if f.dropping {
                // dropItem(new ItemStack(block, 1, getDropItemMetadata(metadata)), 0): sand and gravel drop damage 0
                self.entity_drops.push((f.base.x, f.base.y, f.base.z, ItemStack::new(f.block, 1, 0)));
            }
        } else if f.falling_ticks > 100 && !(1..=256).contains(&y) || f.falling_ticks > 600 {
            if f.dropping {
                self.entity_drops.push((f.base.x, f.base.y, f.base.z, ItemStack::new(f.block, 1, 0)));
            }
            f.base.removed = true;
        }
    }

    /// `World.canPlace(block, x, y, z, true, 1, null, null)` for sand and gravel (collision checks skipped): the
    /// position holds nothing, a liquid, fire or a replaceable block, and `canBePlaced` (air or replaceable).
    fn falling_can_place(&mut self, block: i32, x: i32, y: i32, z: i32) -> bool {
        let old = self.get_block(x, y, z);
        let replaceable = |id: i32| block::by_id(id).expect("registered").material.props().replaceable;
        let empty = old == 0 || [8, 9, 10, 11, 51].contains(&old) || replaceable(old);
        // (an old block of material DECORATION only matters for anvils)
        block > 0 && empty && (old == 0 || replaceable(old))
    }

    /// `Entity.move(dx, dy, dz)` (no sneaking: not a player): clipped against the collision boxes along y, x, z;
    /// stepping (`stepHeight` > 0) is not reachable yet; then position, collision flags, fall distance, the velocity
    /// components that collided, block collisions, and fire.
    pub(super) fn move_entity(&mut self, e: &mut EntityBase, mut dx: f64, mut dy: f64, mut dz: f64, makes_steps: bool) {
        if e.no_clip {
            e.shape.move_by(dx, dy, dz);
            e.x = (e.shape.min_x + e.shape.max_x) / 2.0;
            e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;
            e.z = (e.shape.min_z + e.shape.max_z) / 2.0;
            return;
        }
        e.eye_height_sneak_offset *= 0.4f32;
        if e.in_cobweb {
            e.in_cobweb = false;
            dx *= 0.25;
            dy *= 0.05f32 as f64;
            dz *= 0.25;
            e.velocity_x = 0.0;
            e.velocity_y = 0.0;
            e.velocity_z = 0.0;
        }
        let (dx0, dy0, dz0) = (dx, dy, dz);
        let boxes = self.get_collisions(&e.shape.expanded(dx, dy, dz));
        for b in &boxes {
            dy = b.intersect_y(&e.shape, dy);
        }
        e.shape.move_by(0.0, dy, 0.0);
        if !e.immovable && dy0 != dy {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        let was_on_ground = e.on_ground || dy0 != dy && dy0 < 0.0;
        for b in &boxes {
            dx = b.intersect_x(&e.shape, dx);
        }
        e.shape.move_by(dx, 0.0, 0.0);
        if !e.immovable && dx0 != dx {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        for b in &boxes {
            dz = b.intersect_z(&e.shape, dz);
        }
        e.shape.move_by(0.0, 0.0, dz);
        if !e.immovable && dz0 != dz {
            dx = 0.0;
            dy = 0.0;
            dz = 0.0;
        }
        assert!(
            !(e.step_height > 0.0 && was_on_ground && e.eye_height_sneak_offset < 0.05 && (dx0 != dx || dz0 != dz)),
            "Entity.move stepping not ported"
        );
        e.x = (e.shape.min_x + e.shape.max_x) / 2.0;
        e.y = e.shape.min_y + e.eye_height as f64 - e.eye_height_sneak_offset as f64;
        e.z = (e.shape.min_z + e.shape.max_z) / 2.0;
        e.colliding_horizontally = dx0 != dx || dz0 != dz;
        e.colliding_vertically = dy0 != dy;
        e.on_ground = dy0 != dy && dy0 < 0.0;
        e.colliding = e.colliding_horizontally || e.colliding_vertically;
        // checkFallDamage: takeFallDamage only passes it to a rider (none)
        if e.on_ground {
            if e.fall_distance > 0.0 {
                e.fall_distance = 0.0;
            }
        } else if dy < 0.0 {
            e.fall_distance = (e.fall_distance as f64 - dy) as f32;
        }
        if dx0 != dx {
            e.velocity_x = 0.0;
        }
        if dy0 != dy {
            e.velocity_y = 0.0;
        }
        if dz0 != dz {
            e.velocity_z = 0.0;
        }
        assert!(!makes_steps, "step sounds / onSteppedOn not ported");
        self.check_block_collisions(e);
        // fire: isInWaterOrRain (inWater is only updated by baseTick), takeFireDamage changes nothing on these
        let wet = self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z))
            || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z));
        if self.contains_fire_source(&e.shape.contract(0.001, 0.001, 0.001)) {
            if !wet {
                e.on_fire_timer += 1;
                if e.on_fire_timer == 0 {
                    // setOnFireFor(8)
                    if e.on_fire_timer < 160 {
                        e.on_fire_timer = 160;
                    }
                }
            }
        } else if e.on_fire_timer <= 0 {
            e.on_fire_timer = -e.safe_on_fire_time;
        }
        if wet && e.on_fire_timer > 0 {
            e.on_fire_timer = -e.safe_on_fire_time; // (and a fizz sound with the entity's own Random)
        }
    }

    /// `World.getCollisions(entity, box)`: the collision boxes of the blocks in the columns the box covers (loaded
    /// chunks, from one below), x outer, z, y; then other entities' boxes (none here: no boats or minecarts).
    fn get_collisions(&mut self, b: &Aabb) -> Vec<Aabb> {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        let mut out = Vec::new();
        for x in x0..x1 {
            for z in z0..z1 {
                if self.is_chunk_loaded_at(x >> 4, z >> 4) {
                    for y in y0 - 1..y1 {
                        let id = self.get_block(x, y, z);
                        if id == 85 || id == 113 {
                            self.fence_collisions(id, x, y, z, b, &mut out);
                        } else if id > 0 && block::by_id(id).is_some() {
                            if let Some(c) = self.collision_box(id, x, y, z) {
                                if b.intersects(&c) {
                                    out.push(c);
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// `Block.addCollisions` / `getCollisionShape` of the block at a position, for the classes ported so far.
    fn collision_box(&mut self, id: i32, x: i32, y: i32, z: i32) -> Option<Aabb> {
        let props = block::by_id(id).expect("registered");
        let table = |s: &[f64; 6]| {
            Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5])
        };
        match id {
            // null: liquids, plants, rails, torches, fire, vines, cobweb, sugar cane, wire, levers, buttons, plates,
            // tripwire and hooks, signs, portals
            8 | 9 | 10 | 11 | 6 | 31 | 32 | 37 | 38 | 39 | 40 | 59 | 104 | 105 | 115 | 141 | 142 | 27 | 28 | 66 | 157 | 50
            | 75 | 76 | 51 | 106 | 30 | 83 | 55 | 69 | 77 | 143 | 70 | 72 | 147 | 148 | 131 | 132 | 63 | 68 | 90 | 119 => None,
            // SnowLayerBlock: (metadata & 7) * 0.125 high (float); a layer of metadata 0 is a flat plane
            78 => {
                let m = self.get_block_metadata(x, y, z) & 7;
                let s = props.shape;
                let top = (y as f32 + m as f32 * 0.125f32) as f64;
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], top, z as f64 + s[5]))
            }
            // SlabBlock.addCollisions: updateShape (double: full; top half if metadata & 8), then the default
            43 | 125 => Some(Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0)),
            44 | 126 => {
                let top = self.get_block_metadata(x, y, z) & 8 != 0;
                let (a, b) = if top { (0.5, 1.0) } else { (0.0, 0.5) };
                Some(Aabb::new(x as f64, y as f64 + a, z as f64, x as f64 + 1.0, y as f64 + b, z as f64 + 1.0))
            }
            // CactusBlock: inset 1/16 (float arithmetic)
            81 => {
                let i = 0.0625f32;
                Some(Aabb::new(
                    (x as f32 + i) as f64,
                    y as f64,
                    (z as f32 + i) as f64,
                    ((x + 1) as f32 - i) as f64,
                    ((y + 1) as f32 - i) as f64,
                    ((z + 1) as f32 - i) as f64,
                ))
            }
            // SoulSandBlock: 1/8 lower
            88 => Some(Aabb::new(x as f64, y as f64, z as f64, (x + 1) as f64, ((y + 1) as f32 - 0.125f32) as f64, (z + 1) as f64)),
            // FarmlandBlock: a full cube
            60 => Some(Aabb::new(x as f64, y as f64, z as f64, (x + 1) as f64, (y + 1) as f64, (z + 1) as f64)),
            // CarpetBlock: y + 0 * 0.0625 - a flat plane
            171 => {
                let s = props.shape;
                Some(Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], (y as f32 + 0.0f32) as f64, z as f64 + s[5]))
            }
            // FenceGateBlock: none when open (metadata & 4), else a 1.5 high bar across its facing (float arithmetic)
            107 => {
                let m = self.get_block_metadata(x, y, z);
                if m & 4 != 0 {
                    None
                } else if m != 2 && m != 0 {
                    Some(Aabb::new(
                        (x as f32 + 0.375f32) as f64,
                        y as f64,
                        z as f64,
                        (x as f32 + 0.625f32) as f64,
                        (y as f32 + 1.5f32) as f64,
                        (z + 1) as f64,
                    ))
                } else {
                    Some(Aabb::new(
                        x as f64,
                        y as f64,
                        (z as f32 + 0.375f32) as f64,
                        (x + 1) as f64,
                        (y as f32 + 1.5f32) as f64,
                        (z as f32 + 0.625f32) as f64,
                    ))
                }
            }
            // LilyPadBlock: its bounds (it skips boats only)
            111 => Some(table(&props.shape)),
            // bounds from updateShape state (beds, chests, anvils, daylight sensors)
            26 | 54 | 145 | 146 | 151 => panic!("collision box of block {id} (bounds from updateShape state) not ported"),
            _ if DEFAULT_COLLISION.contains(&id) => Some(table(&props.shape)),
            other => panic!("collision box of block {other} ({}) not ported", props.class),
        }
    }

    /// `FenceBlock.addCollisions`: a post, 1.5 high, extended towards connected sides - a z bar if north or south
    /// connects, an x bar if east or west does (or neither z side), each added if it meets the box. (Vanilla leaves
    /// the fence's bounds set to the last shape; nothing ported reads them.)
    fn fence_collisions(&mut self, id: i32, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let north = self.fence_connects(id, x, y, z - 1);
        let south = self.fence_connects(id, x, y, z + 1);
        let west = self.fence_connects(id, x - 1, y, z);
        let east = self.fence_connects(id, x + 1, y, z);
        let mut add = |x0: f32, z0: f32, x1: f32, z1: f32| {
            let c = Aabb::new(x as f64 + x0 as f64, y as f64, z as f64 + z0 as f64, x as f64 + x1 as f64, y as f64 + 1.5, z as f64 + z1 as f64);
            if b.intersects(&c) {
                out.push(c);
            }
        };
        let (mut x0, mut x1, mut z0, mut z1) = (0.375f32, 0.625f32, 0.375f32, 0.625f32);
        if north {
            z0 = 0.0;
        }
        if south {
            z1 = 1.0;
        }
        if north || south {
            add(x0, z0, x1, z1);
        }
        let (zz0, zz1) = (0.375f32, 0.625f32);
        if west {
            x0 = 0.0;
        }
        if east {
            x1 = 1.0;
        }
        if west || east || !north && !south {
            add(x0, zz0, x1, zz1);
        }
    }

    /// `FenceBlock.shouldConnectTo`: the same fence or a fence gate, else an opaque full cube that is not a pumpkin
    /// or melon (material PUMPKIN).
    fn fence_connects(&mut self, id: i32, x: i32, y: i32, z: i32) -> bool {
        let other = self.get_block(x, y, z);
        if other == id || other == 107 {
            return true;
        }
        match block::by_id(other) {
            Some(b) => b.material.props().solid_blocking && b.is_cube && b.material != Material::Pumpkin,
            None => false,
        }
    }

    /// `Entity.checkBlockCollisions`: `onEntityCollision` of every block the box (shrunk by 0.001) touches.
    fn check_block_collisions(&mut self, e: &mut EntityBase) {
        let x0 = floor_d(e.shape.min_x + 0.001);
        let y0 = floor_d(e.shape.min_y + 0.001);
        let z0 = floor_d(e.shape.min_z + 0.001);
        let x1 = floor_d(e.shape.max_x - 0.001);
        let y1 = floor_d(e.shape.max_y - 0.001);
        let z1 = floor_d(e.shape.max_z - 0.001);
        if !self.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
            return;
        }
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    match self.get_block(x, y, z) {
                        // onCobwebCollision
                        30 => {
                            e.in_cobweb = true;
                            e.fall_distance = 0.0;
                        }
                        88 => {
                            e.velocity_x *= 0.4;
                            e.velocity_z *= 0.4;
                        }
                        id @ (70 | 72 | 147 | 148 | 132 | 143 | 28 | 90 | 119) => {
                            panic!("an entity touching block {id} (onEntityCollision) is not ported")
                        }
                        77 => {} // stone button: only wooden ones (143) react
                        _ => {}  // Block.onEntityCollision (incl. cactus damage and TNT's arrows: no effect here)
                    }
                }
            }
        }
    }

    /// `World.containsFireSource(box)`: fire or lava in the blocks the box covers, if loaded.
    fn contains_fire_source(&mut self, b: &Aabb) -> bool {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if self.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
            for x in x0..x1 {
                for y in y0..y1 {
                    for z in z0..z1 {
                        let id = self.get_block(x, y, z);
                        if id == 51 || id == 10 || id == 11 {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }
}

/// Blocks whose collision box is their bounds (`Block.getCollisionShape` not overridden by their class or its
/// superclasses, and bounds not changed by `updateShape` on the server).
const DEFAULT_COLLISION: [i32; 75] = [
    1, 2, 3, 4, 5, 7, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 35, 41, 42, 45, 46, 47, 48, 49, 52, 56, 57,
    58, 61, 62, 73, 74, 79, 80, 82, 84, 86, 87, 89, 91, 93, 94, 95, 97, 98, 99, 100, 103, 110, 112, 116, 121, 122, 123,
    124, 129, 130, 133, 137, 138, 140, 149, 150, 152, 153, 155, 158, 159, 170, 172, 173,
];
