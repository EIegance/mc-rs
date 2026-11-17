//! Item entities (`ItemEntity.tick` with `Entity.baseTick`), bug-for-bug: gravity, `pushAwayFrom` out of full
//! cubes, `Entity.move`, lava bounces, merging with nearby stacks, ground friction from the block below, the 6000-tick
//! despawn, water drag along the liquid's flow (`World.applyLiquidDrag`, `LiquidBlock.getFlow`), fire and lava
//! damage. Their own `Random` (`Entity.random`) is pinned when added (see `World::add_entity`).
//!
//! Not ported (panics): merging stacks with NBT (`NbtCompound.equals`), portals, pickup by players / hoppers (no
//! players: refused upstream).

use super::*;
use crate::entity::{Aabb, Entity, ItemEntity};
use crate::math_helper::{floor_d, sqrt_d};

impl World {
    /// `ItemEntity.tick`.
    pub(super) fn item_tick(&mut self, it: &mut ItemEntity) {
        let changing = self.small_base_tick(&mut it.base, &mut it.health);
        self.portal_resume = false;
        if changing {
            // Entity.changeDimension: the item as it is now goes over, this one is removed
            let to = if self.dimension == -1 { 0 } else { -1 };
            let mut old = it.clone();
            old.base.dimension = to;
            self.push_transfer(Entity::Item(old), to);
            it.base.removed = true;
            return;
        }
        if it.pickup_delay > 0 {
            it.pickup_delay -= 1;
        }
        let (lx, ly, lz) = (it.base.x, it.base.y, it.base.z);
        it.base.velocity_y -= 0.04f32 as f64;
        let mid_y = (it.base.shape.min_y + it.base.shape.max_y) / 2.0;
        let (x, z) = (it.base.x, it.base.z);
        it.base.no_clip = self.push_away_from(&mut it.base, &mut it.random, x, mid_y, z);
        let (vx, vy, vz) = (it.base.velocity_x, it.base.velocity_y, it.base.velocity_z);
        let (damage, fizz) = self.move_entity_ex(&mut it.base, vx, vy, vz, false, true);
        if self.item_move_after(it, damage, fizz, lx, lz) {
            return;
        }
        self.item_tick_rest(it, lx, ly, lz);
    }

    /// `ItemEntity.tick` after its `move`: the lava bounce and the merging every 25 ticks or when the block changed, the friction, the age.
    /// It also runs on the removed old item in the destination of an end portal ([`World::end_portal_tail`]; `(lx, ly, lz)` is then where
    /// `setPositionAndAngles` put it).
    pub(super) fn item_tick_rest(&mut self, it: &mut ItemEntity, lx: f64, ly: f64, lz: f64) {
        // (int) casts truncate towards zero, for x and z in every world (the extension's Deep changes no horizontal rule). Only y: in a world
        // with rows below 0 it floors: the cell an item at y -3.5 is in is -4, and a cast read the cell above it, so an item sinking through a
        // block row below 0 was seen to change cells a row late; vanilla bounds: the cast
        let cell_y = |v: f64| if self.bounds.min_y < 0 { floor_d(v) } else { v as i32 };
        let moved = (lx as i32) != (it.base.x as i32) || cell_y(ly) != cell_y(it.base.y) || (lz as i32) != (it.base.z as i32);
        if moved || it.base.ticks % 25 == 0 {
            if self.get_material(floor_d(it.base.x), floor_d(it.base.y), floor_d(it.base.z)) == Material::Lava {
                it.base.velocity_y = 0.2f32 as f64;
                it.base.velocity_x = ((it.random.next_float() - it.random.next_float()) * 0.2f32) as f64;
                it.base.velocity_z = ((it.random.next_float() - it.random.next_float()) * 0.2f32) as f64;
                // `playSound("random.fizz", 0.4F, 2.0F + nextFloat() * 0.4F)`: `World.playSound(entity, ...)` at `y - yOffset`
                let pitch = 2.0f32 + it.random.next_float() * 0.4f32;
                let (sx, sy, sz) = (it.base.x, it.base.y - it.base.eye_height as f64, it.base.z);
                self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.4f32, pitch, except: None });
            }
            // (`!world.isMultiplayer`: a client that has the items from a server does not merge them)
            if !self.empty_for_missing {
                self.item_merge_nearby(it);
            }
        }
        let mut f = 0.98f32;
        if it.base.on_ground {
            f = 0.58800006f32;
            let below = self.get_block(floor_d(it.base.x), floor_d(it.base.shape.min_y) - 1, floor_d(it.base.z));
            if below > 0 {
                f = block::by_id(below).expect("registered").slipperiness * 0.98f32;
            }
        }
        it.base.velocity_x *= f as f64;
        it.base.velocity_y *= 0.98f32 as f64;
        it.base.velocity_z *= f as f64;
        if it.base.on_ground {
            it.base.velocity_y *= -0.5;
        }
        it.age += 1;
        if !self.empty_for_missing && it.age >= 6000 {
            it.base.removed = true;
        }
    }

    /// `ItemEntity.tick` on a client world (`ClientWorld`, which has `empty_for_missing`) for an item the server told about:
    /// gravity, the blocks, the friction; no merging and no despawn (`world.isMultiplayer`). The server's position packets set the
    /// item right.
    pub fn client_item_tick(&mut self, it: &mut ItemEntity) {
        let heard_before = self.heard.len();
        self.item_tick(it);
        // (a portal the item touched: the server moves it, not the client)
        self.pending_transfers.clear();
        self.drop_sounds_since(heard_before);
    }

    /// The sounds an entity's tick logged in a client world since `heard_before` were `Entity.playSound` = `World.playSound(entity, ...)` (the
    /// lava bounce's fizz, a burning item put out by water ...): the client's listener for it is empty, so the draws were made and nothing
    /// is heard; the server's packet 62 is what the player hears. World events stay.
    pub(super) fn drop_sounds_since(&mut self, heard_before: usize) {
        let mut at = 0;
        self.heard.retain(|ev| {
            at += 1;
            at <= heard_before || !matches!(ev, EntityEvent::Sound { .. })
        });
    }

    /// What `Entity.move` did to an item on the way: a nether portal touched (`onPortalCollision`, facing from `(lx, lz)`), the end portal
    /// (`changeDimension`: true, the caller's tick ends), cactus and fire hurting it for 1, a burning item put out by rain (the fizz).
    pub(super) fn item_move_after(&mut self, it: &mut ItemEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) -> bool {
        for op in damage {
            if op == crate::entity::HazardOp::Portal {
                // PortalBlock.onEntityCollision: Entity.onPortalCollision (facing from the position it came from)
                it.base.on_portal_collision(lx, lz);
                continue;
            }
            if op == crate::entity::HazardOp::EndPortal {
                // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1): in the End the item goes to the overworld's spawn,
                // elsewhere to the End (the rest of this object's tick is thrown away)
                self.queue_end_portal_change(Entity::Item(it.clone()));
                it.base.removed = true;
                return true;
            }
            small_take_damage(&mut it.base, &mut it.health, 1.0);
        }
        if fizz {
            // Entity.move: a burning item put out by water: playSound("random.fizz", 0.7F, 1.6F + (r - r) * 0.4F)
            let pitch = 1.6f32 + (it.random.next_float() - it.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (it.base.x, it.base.y - it.base.eye_height as f64, it.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
        false
    }

    /// `Entity.baseTick` for an item: water drag (`ItemEntity.checkWaterCollisions`: the full box, and it does not
    /// set `inWater`), the fire timer (1 damage every 20 ticks), lava (4 damage, on fire for 15 s, fall distance
    /// halved), the void below y -64. (Portals: not ported; no sprint particles.)
    pub(super) fn small_base_tick(&mut self, base: &mut crate::entity::EntityBase, health: &mut i32) -> bool {
        // the portal step comes first: true when `changeDimension` is due (the tick ends there)
        if !self.portal_resume && Self::portal_step(base, false, self.nether_allowed) {
            return true;
        }
        let shape = base.shape;
        self.apply_liquid_drag(&shape, Material::Water, base);
        if base.on_fire_timer > 0 {
            if base.on_fire_timer % 20 == 0 {
                small_take_damage(base, health, 1.0);
            }
            base.on_fire_timer -= 1;
        }
        let lava_box = Aabb::new(
            shape.min_x + 0.1f32 as f64,
            shape.min_y + 0.4f32 as f64,
            shape.min_z + 0.1f32 as f64,
            shape.max_x - 0.1f32 as f64,
            shape.max_y - 0.4f32 as f64,
            shape.max_z - 0.1f32 as f64,
        );
        if self.contains_material(&lava_box, Material::Lava) {
            // takeLavaDamage: takeDamage(LAVA, 4), setOnFireFor(15)
            small_take_damage(base, health, 4.0);
            if base.on_fire_timer < 300 {
                base.on_fire_timer = 300;
            }
            base.fall_distance *= 0.5f32;
        }
        if base.y < self.void_y() {
            base.removed = true; // voidTick
        }
        base.set_fire_flag(base.on_fire_timer > 0);
        base.first_tick = false;
        false
    }

    /// PERF-6: may the cells of one section row (fixed `x`, the section of `y`, the chunk column of `z`) be skipped in a
    /// box scan for material `m`? Only when every one of them reads as air (the chunk's section is missing or empty) or,
    /// for water / lava, holds no liquid: then none can answer "material found" (air has no material match, and a
    /// non-liquid is not water or lava). Cells outside the world or the height range read 0 without touching a chunk.
    /// The chunk is loaded here exactly when the scan's first cell of the row would have loaded it (`get_block`), so a
    /// scan loads the same chunks in the same order. A chunk that stays absent (assumed loaded, or empty-for-missing)
    /// is never skipped: the cells are read one by one as before.
    pub(super) fn box_row_skippable(&mut self, x: i32, y: i32, z: i32, m: Material) -> bool {
        if !super::in_world(x, z) || !self.bounds.contains_y(y) {
            return true;
        }
        let key = (x >> 4, z >> 4);
        if self.chunks.get(&key).is_none() {
            let _ = self.get_block(x, y, z);
        }
        match self.chunks.get(&key) {
            None => false,
            // (a band row: a band not parsed yet is read cell by cell, which parses it)
            Some(c) if !(0..256).contains(&y) && c.ext.as_ref().is_some_and(|e| crate::chunk_bands::Band::of_y(y).is_some_and(|b| e.is_pending(b))) => false,
            Some(c) => match c.section_at(y) {
                None => true,
                Some(s) => {
                    if matches!(m, Material::Water | Material::Lava) {
                        s.liquid_block_count() == 0
                    } else {
                        s.non_air_block_count() == 0
                    }
                }
            },
        }
    }

    /// PERF-6: visits the cells of a box in the order `x`, `y`, `z` (ascending), skipping the rows
    /// [`box_row_skippable`](Self::box_row_skippable) accepts; `f` returns true to stop the scan (returns true then).
    /// A box inside one chunk column checks a whole section row at once; a box across several checks each `y` row's
    /// column runs in the visiting order, so chunk loads happen at the same cell as before.
    pub(super) fn scan_box_cells(
        &mut self,
        (x0, y0, z0): (i32, i32, i32),
        (x1, y1, z1): (i32, i32, i32),
        m: Material,
        mut f: impl FnMut(&mut World, i32, i32, i32) -> bool,
    ) -> bool {
        let single_column = z0 < z1 && z0 >> 4 == (z1 - 1) >> 4;
        for x in x0..x1 {
            let mut y = y0;
            while y < y1 {
                let ye = y1.min((y | 15).saturating_add(1));
                if single_column && self.box_row_skippable(x, y, z0, m) {
                    y = ye;
                    continue;
                }
                for yy in y..ye {
                    let mut z = z0;
                    while z < z1 {
                        let ze = z1.min((z | 15).saturating_add(1));
                        if !single_column && self.box_row_skippable(x, yy, z, m) {
                            z = ze;
                            continue;
                        }
                        for zz in z..ze {
                            if f(self, x, yy, zz) {
                                return true;
                            }
                        }
                        z = ze;
                    }
                }
                y = ye;
            }
        }
        false
    }

    /// `World.containsMaterial(box, material)` (no loaded check).
    fn contains_material(&mut self, b: &Aabb, m: Material) -> bool {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        self.scan_box_cells((x0, y0, z0), (x1, y1, z1), m, |w, x, y, z| {
            let id = w.get_block(x, y, z);
            id != 0 && block::by_id(id).is_some_and(|p| p.material == m)
        })
    }

    /// `World.applyLiquidDrag(box, material, entity)`: the flow of every block of the liquid reaching into the box
    /// (its surface `y + 1 - heightLoss` at or under the box's top + 1), summed; normalized (float sqrt) and added to
    /// the velocity scaled by 0.014. True if any was found.
    pub(super) fn apply_liquid_drag_pub(&mut self, b: &Aabb, m: Material, e: &mut crate::entity::EntityBase) -> bool {
        self.apply_liquid_drag(b, m, e)
    }

    pub(super) fn contains_material_pub(&mut self, b: &Aabb, m: Material) -> bool {
        self.contains_material(b, m)
    }

    fn apply_liquid_drag(&mut self, b: &Aabb, m: Material, e: &mut crate::entity::EntityBase) -> bool {
        let (x0, x1) = (floor_d(b.min_x), floor_d(b.max_x + 1.0));
        let (y0, y1) = (floor_d(b.min_y), floor_d(b.max_y + 1.0));
        let (z0, z1) = (floor_d(b.min_z), floor_d(b.max_z + 1.0));
        if !self.is_area_loaded_box(x0, y0, z0, x1, y1, z1) {
            return false;
        }
        // (`Vec3d var11 = getVec3dPool().create(0, 0, 0)`)
        self.vec3_pool.create_n(1);
        let mut found = false;
        let mut v = (0.0f64, 0.0f64, 0.0f64);
        self.scan_box_cells((x0, y0, z0), (x1, y1, z1), m, |w, x, y, z| {
            let id = w.get_block(x, y, z);
            if id != 0 && block::by_id(id).is_some_and(|p| p.material == m) {
                let surface = (y + 1) as f64 - height_loss(w.get_block_metadata(x, y, z)) as f64;
                if y1 as f64 >= surface {
                    found = true;
                    let f = w.liquid_flow(m, x, y, z);
                    v = (v.0 + f.0, v.1 + f.1, v.2 + f.2);
                }
            }
            false
        });
        // (`flow.length() > 0.0 && entity.hasLiquidCollision()`)
        if length(v) > 0.0 && !self.liquid_push_off {
            let n = normalize(v);
            self.vec3_pool.create_n(1);
            let s = 0.014;
            e.velocity_x += n.0 * s;
            e.velocity_y += n.1 * s;
            e.velocity_z += n.2 * s;
        }
        found
    }

    /// `LiquidBlock.getFlow`: towards lower neighbours (or through a gap above a lower one), and for a falling
    /// liquid (metadata >= 8) next to a solid side, downwards by 6; normalized.
    fn liquid_flow(&mut self, m: Material, x: i32, y: i32, z: i32) -> (f64, f64, f64) {
        // (`getVec3dPool().create(0, 0, 0)`, one more for each `add` and `normalize`)
        self.vec3_pool.create_n(1);
        let mut v = (0.0f64, 0.0f64, 0.0f64);
        let depth = self.liquid_depth(m, x, y, z);
        for k in 0..4 {
            let (mut nx, ny, mut nz) = (x, y, z);
            if k == 0 {
                nx -= 1;
            }
            if k == 1 {
                nz -= 1;
            }
            if k == 2 {
                nx += 1;
            }
            if k == 3 {
                nz += 1;
            }
            let mut d = self.liquid_depth(m, nx, ny, nz);
            if d < 0 {
                if !self.get_material(nx, ny, nz).props().blocks_movement {
                    d = self.liquid_depth(m, nx, ny - 1, nz);
                    if d >= 0 {
                        let w = d - (depth - 8);
                        self.vec3_pool.create_n(1);
                        v = (v.0 + ((nx - x) * w) as f64, v.1 + ((ny - y) * w) as f64, v.2 + ((nz - z) * w) as f64);
                    }
                }
            } else {
                let w = d - depth;
                self.vec3_pool.create_n(1);
                v = (v.0 + ((nx - x) * w) as f64, v.1 + ((ny - y) * w) as f64, v.2 + ((nz - z) * w) as f64);
            }
        }
        if self.get_block_metadata(x, y, z) >= 8 {
            let solid = self.liquid_face_solid(m, x, y, z - 1, 2)
                || self.liquid_face_solid(m, x, y, z + 1, 3)
                || self.liquid_face_solid(m, x - 1, y, z, 4)
                || self.liquid_face_solid(m, x + 1, y, z, 5)
                || self.liquid_face_solid(m, x, y + 1, z - 1, 2)
                || self.liquid_face_solid(m, x, y + 1, z + 1, 3)
                || self.liquid_face_solid(m, x - 1, y + 1, z, 4)
                || self.liquid_face_solid(m, x + 1, y + 1, z, 5);
            if solid {
                let n = normalize(v);
                self.vec3_pool.create_n(2);
                v = (n.0, n.1 - 6.0, n.2);
            }
        }
        self.vec3_pool.create_n(1);
        normalize(v)
    }

    /// `LiquidBlock.getLiquidDepth`: -1 if not this liquid, else the metadata (falling: 0).
    fn liquid_depth(&mut self, m: Material, x: i32, y: i32, z: i32) -> i32 {
        if self.get_material(x, y, z) != m {
            return -1;
        }
        let d = self.get_block_metadata(x, y, z);
        if d >= 8 { 0 } else { d }
    }

    /// `LiquidBlock.isFaceSolid`: not the same liquid; the top face always; ice never; else a solid material.
    fn liquid_face_solid(&mut self, m: Material, x: i32, y: i32, z: i32, face: i32) -> bool {
        let other = self.get_material(x, y, z);
        if other == m {
            false
        } else if face == 1 {
            true
        } else if other == Material::Ice {
            false
        } else {
            other.props().solid
        }
    }

    /// `Entity.pushAwayFrom(x, y, z)`: inside blocks (any block collision, or a full cube where its centre is), it is
    /// pushed towards the nearest open side (never down - vanilla computes that side but does not test it) at
    /// `nextFloat() * 0.2 + 0.1` from its own Random; true if pushed.
    pub(super) fn push_away_from(&mut self, base: &mut crate::entity::EntityBase, random: &mut mc_jvm::JavaRandom, x: f64, y: f64, z: f64) -> bool {
        let (bx, by, bz) = (floor_d(x), floor_d(y), floor_d(z));
        let (fx, fy, fz) = (x - bx as f64, y - by as f64, z - bz as f64);
        let shape = base.shape;
        let boxes = self.get_block_collisions(&shape);
        if boxes.is_empty() && !self.is_full_cube(bx, by, bz) {
            return false;
        }
        // `bp_hopper_bowl`: an item inside a hopper's bowl is held by its rim; the only way out is up (`bowl_confines`)
        let held = self.bowl_confines(bx, by, bz, fx, fz);
        let west = !held && !self.is_full_cube(bx - 1, by, bz);
        let east = !held && !self.is_full_cube(bx + 1, by, bz);
        let _down = !self.is_full_cube(bx, by - 1, bz);
        let up = !self.is_full_cube(bx, by + 1, bz);
        let north = !held && !self.is_full_cube(bx, by, bz - 1);
        let south = !held && !self.is_full_cube(bx, by, bz + 1);
        let mut side = 3;
        let mut best = 9999.0;
        if west && fx < best {
            best = fx;
            side = 0;
        }
        if east && 1.0 - fx < best {
            best = 1.0 - fx;
            side = 1;
        }
        if up && 1.0 - fy < best {
            best = 1.0 - fy;
            side = 3;
        }
        if north && fz < best {
            best = fz;
            side = 4;
        }
        if south && 1.0 - fz < best {
            side = 5;
        }
        let speed = random.next_float() * 0.2f32 + 0.1f32;
        match side {
            0 => base.velocity_x = -speed as f64,
            1 => base.velocity_x = speed as f64,
            3 => base.velocity_y = speed as f64,
            4 => base.velocity_z = -speed as f64,
            5 => base.velocity_z = speed as f64,
            _ => {}
        }
        true
    }

    /// `World.isFullCube(x, y, z)`: the block's collision shape (`getCollisionShape`) averages a side of at least 1.
    fn is_full_cube(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        if id == 0 || block::by_id(id).is_none() {
            return false;
        }
        // `bp_hopper_bowl` (modern 1.13 shapes): a hopper is a bowl, not a full cube (1.6.4's `addCollisions` leaves its bounds at a full cube)
        if id == 154 && self.hopper_bowl_on() {
            return false;
        }
        match self.collision_shape(id, x, y, z) {
            Some(b) => ((b.max_x - b.min_x) + (b.max_y - b.min_y) + (b.max_z - b.min_z)) / 3.0 >= 1.0,
            None => false,
        }
    }

    /// Whether `bp_hopper_bowl` is on for this (server) world.
    pub(super) fn hopper_bowl_on(&self) -> bool {
        !self.is_multiplayer && self.backports.is(mc_backports::Feature::HopperBowl)
    }

    /// `bp_hopper_bowl`: the point (`fx`, `fz` its fractions in the cell) lies over the cavity of the hopper at the cell (inside the 1/8 rim walls), so
    /// `push_away_from` may not shove it out through a side: a drop at a mob's feet is half a box into the bowl's floor and would be sent through the
    /// rim and the chamber's wall; it goes up (and is taken by the hopper) instead.
    fn bowl_confines(&mut self, x: i32, y: i32, z: i32, fx: f64, fz: f64) -> bool {
        self.hopper_bowl_on() && (0.125..=0.875).contains(&fx) && (0.125..=0.875).contains(&fz) && self.get_block(x, y, z) == 154
    }

    /// `ItemEntity.mergeWithNearbyItems`: `mergeWith` each item entity in the box grown by 0.5 sideways (itself
    /// included: that call does nothing), in query order.
    fn item_merge_nearby(&mut self, it: &mut ItemEntity) {
        let b = it.base.shape;
        let query = Aabb::new(b.min_x - 0.5, b.min_y, b.min_z - 0.5, b.max_x + 0.5, b.max_y, b.max_z + 0.5);
        for id in self.items_in_box(&query) {
            if id == it.base.id {
                continue;
            }
            let Some(Entity::Item(other)) = self.entity_map.get_mut(&id) else { continue };
            item_merge_with(it, other);
        }
    }
}

/// `ItemEntity.takeDamage(source, amount)` (not invulnerable; nether stars only resist explosions): health as an int
/// after float arithmetic; removed at 0.
/// (`ExperienceOrbEntity.takeDamage` is the same.)
pub(super) fn small_take_damage(base: &mut crate::entity::EntityBase, health: &mut i32, amount: f32) {
    base.damaged = true; // markDamaged
    *health = (*health as f32 - amount) as i32;
    if *health <= 0 {
        base.removed = true;
    }
}

/// `this.mergeWith(item)`: both alive and the same item (and NBT, and metadata for items with subtypes); the smaller
/// stack merges into the larger (by calling it the other way round); if they fit, `item` takes the sum, the longer
/// pickup delay and the lower age, and `this` is removed.
fn item_merge_with(this: &mut ItemEntity, item: &mut ItemEntity) -> bool {
    if this.base.removed || item.base.removed || this.is_show() || item.is_show() {
        return false;
    }
    let (mine, theirs) = (&this.stack, &item.stack);
    if theirs.id != mine.id {
        return false;
    }
    if theirs.nbt.is_some() != mine.nbt.is_some() {
        return false;
    }
    // `!var3.getNbt().equals(var2.getNbt())` (the names count)
    if theirs.nbt.is_some() && !super::monsters::nbt_matches(theirs.nbt.as_ref(), mine.nbt.as_ref()) {
        return false;
    }
    if crate::item::by_id(theirs.id).is_some_and(|p| p.has_custom_data) && theirs.metadata != mine.metadata {
        return false;
    }
    if theirs.size < mine.size {
        return item_merge_with(item, this);
    }
    if theirs.size + mine.size > theirs.max_size() {
        return false;
    }
    item.stack.size += this.stack.size;
    item.synced_version += 1; // item.setItem(var3)
    item.pickup_delay = item.pickup_delay.max(this.pickup_delay);
    item.age = item.age.min(this.age);
    this.base.removed = true;
    true
}

/// `LiquidBlock.getHeightLoss(metadata)`: (falling counts as 0) + 1 ninths.
pub(super) fn height_loss(mut state: i32) -> f32 {
    if state >= 8 {
        state = 0;
    }
    (state + 1) as f32 / 9.0f32
}

/// `Vec3d.length()` (`MathHelper.sqrt`: a float).
fn length(v: (f64, f64, f64)) -> f64 {
    sqrt_d(v.0 * v.0 + v.1 * v.1 + v.2 * v.2) as f64
}

/// `Vec3d.normalize()`: by the float length; zero below 1e-4.
fn normalize(v: (f64, f64, f64)) -> (f64, f64, f64) {
    let l = sqrt_d(v.0 * v.0 + v.1 * v.1 + v.2 * v.2) as f64;
    if l < 1.0E-4 { (0.0, 0.0, 0.0) } else { (v.0 / l, v.1 / l, v.2 / l) }
}

#[cfg(test)]
#[path = "perf6_items_tests.rs"]
pub(in crate::world) mod perf6_items_tests;
