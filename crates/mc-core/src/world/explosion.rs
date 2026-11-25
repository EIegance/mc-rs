//! Primed TNT and explosions (`PrimedTntEntity`, `Explosion` through `ServerWorld.explode`), block ray tracing for
//! the blast density (`World.rayTrace`, `Block.rayTrace` with each block's `updateShape`), bug-for-bug.
//!
//! Not ported (panics): ray tracing through blocks whose `updateShape` / `rayTrace` overrides are not met yet (stairs,
//! doors, rails, ...), explosion fire (`createFire`: not for TNT), tree bins in the blast's block set (their order
//! would come from identity hashes), damage to bats and to mobs but creepers (players, items and orbs are hurt).

// vanilla's chance tests are kept literally: `!(f > luck)` is not `f <= luck` for NaN
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::*;
use crate::chunk::BlockPos;
use super::mobs::Attacker;
use crate::entity::{Aabb, Entity, MobKind, PrimedTntEntity};
use crate::math_helper::{floor_d, sqrt_d};
use mc_jvm::JavaHashMap;

/// `Explosion.getSource()`: the living entity a blast is credited to (a primed TNT's igniter, a creeper), where that object is (or was last).
#[derive(Clone, Copy, Debug)]
struct BlastCredit {
    id: u64,
    x: f64,
    z: f64,
    /// A `PlayerEntity` (else any other living entity: a skeleton that shot a burning arrow, a creeper).
    player: bool,
}

/// `DamageSource.explosion(explosion).getAttacker()`.
fn explosion_attacker(credit: Option<BlastCredit>) -> Option<Attacker> {
    credit.map(|c| Attacker { id: c.id, x: c.x, y: 0.0, z: c.z, player: c.player, living: true, looting: 0 })
}

/// A hurt player's entity id and its velocity change (`Explosion.damagedPlayers`).
type PlayerVelocity = (u64, (f64, f64, f64));

/// A face and a point.
type Hit = (i32, (f64, f64, f64));

/// `HitResult` of a block hit: the block, the face (0 down .. 5 east) and the hit point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayHit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub face: i32,
    pub point: (f64, f64, f64),
}

impl World {
    /// `PrimedTntEntity.tick`: falls like a falling block (gravity 0.04, drag 0.98, on the ground 0.7 and a -0.5
    /// bounce); when the fuse (80) runs out it is removed and explodes with power 4 at its position.
    pub(super) fn tnt_tick(&mut self, t: &mut PrimedTntEntity) {
        t.base.velocity_y -= 0.04f32 as f64;
        let (vx, vy, vz) = (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z);
        // damage does nothing to it; a fizz (a burning TNT in water or rain) plays a sound
        let (lx, lz) = (t.base.x, t.base.z);
        let (damage, fizz) = self.move_entity_ex(&mut t.base, vx, vy, vz, false, true);
        self.tnt_tick_rest(t, damage, fizz, lx, lz);
    }

    /// `PrimedTntEntity.tick` after the start of its `move`: what the block collisions did, the fizz, the drag, the fuse. It also runs on
    /// the removed old TNT in the destination of an end portal ([`World::end_portal_tail`]), where its explosion is the destination's.
    pub(super) fn tnt_tick_rest(&mut self, t: &mut PrimedTntEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) {
        if self.tnt_move_after(t, damage, fizz, lx, lz) {
            return;
        }
        self.tnt_tick_after_move(t);
    }

    /// What `Entity.move` did to a primed TNT on the way (the same when a piston moves it): the blocks it touched, the fizz of a burning TNT put
    /// out. True when it touched an end portal block (the transfer is queued, the TNT is removed and goes no further).
    pub(super) fn tnt_move_after(&mut self, t: &mut PrimedTntEntity, damage: Vec<crate::entity::HazardOp>, fizz: bool, lx: f64, lz: f64) -> bool {
        // (primed TNT has no base tick: a nether portal only sets `inPortal`)
        let mut hurt = false;
        let mut crossed = false;
        for op in damage {
            match op {
                crate::entity::HazardOp::Portal => t.base.on_portal_block_collision(lx, lz),
                crate::entity::HazardOp::EndPortal => {
                    // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1); the rest of the tick runs in the destination
                    crossed = true;
                    break;
                }
                _ => hurt = true,
            }
        }
        if hurt {
            t.base.damaged = true; // Entity.takeDamage: markDamaged
        }
        if crossed {
            self.queue_end_portal_change(Entity::PrimedTnt(t.clone()));
            t.base.removed = true;
            return true;
        }
        if fizz {
            // Entity.move: `random.fizz` (0.7, 1.6 + (r - r) * 0.4) from its own Random, at its position less yOffset
            let pitch = 1.6f32 + (t.random.next_float() - t.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = (t.base.x, t.base.y - t.base.eye_height as f64, t.base.z);
            self.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
        }
        false
    }

    /// `PrimedTntEntity.tick` after its `move`: the drag, the fuse (and the blast).
    fn tnt_tick_after_move(&mut self, t: &mut PrimedTntEntity) {
        t.base.velocity_x *= 0.98f32 as f64;
        t.base.velocity_y *= 0.98f32 as f64;
        t.base.velocity_z *= 0.98f32 as f64;
        if t.base.on_ground {
            t.base.velocity_x *= 0.7f32 as f64;
            t.base.velocity_z *= 0.7f32 as f64;
            t.base.velocity_y *= -0.5;
        }
        let fuse = t.fuse;
        t.fuse -= 1;
        if fuse <= 0 {
            t.base.removed = true;
            let (x, y, z, id) = (t.base.x, t.base.y, t.base.z, t.base.id);
            self.explosion_drop_all_next = self.backports.is(mc_backports::Feature::ExplosionDrops);
            self.bedrock_blast_next = self.bedrock_tnt.is_some();
            self.explode(Some(id), x, y, z, 4.0);
        }
    }

    /// `Explosion.getSource()` of the blast's source entity, as an id: a primed TNT's igniter, else a living source itself.
    fn explosion_source_id(&self, source: Option<u64>) -> Option<u64> {
        let sid = source?;
        match self.entity_map.get(&sid) {
            Some(Entity::PrimedTnt(t)) => t.igniter,
            Some(Entity::PathMob(_) | Entity::Bat(_)) => Some(sid),
            _ => None,
        }
    }

    /// [`World::explosion_source_id`] with where that object is: in the world, or (a player who died, changed dimension or left; a mob
    /// that died) where its removal left it.
    fn explosion_credit(&self, source: Option<u64>) -> Option<BlastCredit> {
        let id = self.explosion_source_id(source)?;
        Some(match self.entity_or_ghost(id) {
            Some(Entity::Player(p)) => BlastCredit { id, x: p.base.x, z: p.base.z, player: true },
            Some(Entity::PathMob(m)) => BlastCredit { id, x: m.base.x, z: m.base.z, player: false },
            Some(Entity::Bat(b)) => BlastCredit { id, x: b.base.x, z: b.base.z, player: false },
            // (the object's ghost was pushed out of its table: the last position is all that is left, a player the likeliest igniter)
            _ => {
                let (x, _, z) = self.removed_positions.get(&id).copied().unwrap_or((0.0, 0.0, 0.0));
                BlastCredit { id, x, z, player: true }
            }
        })
    }

    /// `TntBlock.onExploded`: a primed TNT at the block centre (float) with a fuse of `nextInt(20) + 10`.
    fn tnt_on_exploded(&mut self, x: i32, y: i32, z: i32, igniter: Option<u64>) {
        // (`if (!world.isMultiplayer)`: a client world does not make the entity, nor draw from its Random)
        if self.is_multiplayer {
            return;
        }
        let mut t = PrimedTntEntity::new((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);
        t.fuse = self.random.next_int_bounded(t.fuse / 4) + t.fuse / 8;
        // `new PrimedTntEntity(world, .., explosion.getSource())`: the blast's credit goes on to the TNT it sets off
        t.igniter = igniter;
        self.add_entity(Entity::PrimedTnt(t));
    }

    /// `TntBlock.use` with flint and steel: the block is primed (`ignite(.., 1)`) and removed (`removeBlock`).
    pub fn light_tnt_block(&mut self, x: i32, y: i32, z: i32) {
        self.light_tnt_block_by(x, y, z, None);
    }

    /// `TntBlock.use` with the player (entity id) who lit it as the igniter.
    pub fn light_tnt_block_by(&mut self, x: i32, y: i32, z: i32, igniter: Option<u64>) {
        self.tnt_ignite_by(x, y, z, igniter);
        self.set_block_with_metadata(x, y, z, 0, 0, 3);
    }

    /// `TntBlock.ignite` with metadata 1 (`onBroken` from a signal): a primed TNT at the block centre, fuse 80.
    pub(super) fn tnt_ignite(&mut self, x: i32, y: i32, z: i32) {
        self.tnt_ignite_by(x, y, z, None);
    }

    /// `TntBlock.ignite(world, x, y, z, 1, igniter)`.
    pub(super) fn tnt_ignite_by(&mut self, x: i32, y: i32, z: i32, igniter: Option<u64>) {
        // (`if (!world.isMultiplayer)`: the client's own world - a predicted placement or a block change next to a TNT block - makes no
        // primed TNT; the server's entity comes in its spawn packet. The one made here was never ticked or removed and was drawn for good)
        if self.is_multiplayer {
            return;
        }
        let mut t = PrimedTntEntity::new((x as f32 + 0.5f32) as f64, (y as f32 + 0.5f32) as f64, (z as f32 + 0.5f32) as f64);
        t.igniter = igniter;
        // world.playSound(entity, "random.fuse", 1, 1) after addEntity: at the entity, its yOffset (eye height here)
        let (sx, sy, sz) = (t.base.x, t.base.y - t.base.eye_height as f64, t.base.z);
        self.add_entity(Entity::PrimedTnt(t));
        self.entity_notify(EntityEvent::Sound { name: "random.fuse", x: sx, y: sy, z: sz, volume: 1.0f32, pitch: 1.0f32, except: None });
    }

    /// `ServerWorld.explode(source, x, y, z, power, false, true)`: `damageEntities` then `damageBlocks(false)`.
    pub fn explode(&mut self, source: Option<u64>, x: f64, y: f64, z: f64, power: f32) {
        self.explode_ext(source, x, y, z, power, true);
    }

    /// `ServerWorld.explode(source, x, y, z, power, false, destructive)`: `damageEntities`, `damageBlocks(false)` (the
    /// sound, and the blocks when destructive), then the `ExplosionPacket` to every player within 64 blocks with the
    /// blocks (cleared when not destructive) and that player's own velocity change.
    pub fn explode_ext(&mut self, source: Option<u64>, x: f64, y: f64, z: f64, power: f32, destructive: bool) {
        self.explode_full(source, x, y, z, power, destructive, false);
    }

    /// `explode(skull, x, y, z, power, false, destructive)` of a wither skull (`charged`: its blast resistance cap).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn explode_skull(&mut self, source: u64, x: f64, y: f64, z: f64, power: f32, destructive: bool, charged: bool) {
        self.explosion_charged_skull = charged;
        self.explode_full(Some(source), x, y, z, power, destructive, false);
        self.explosion_charged_skull = false;
    }

    /// `ServerWorld.explode(source, x, y, z, power, createFire, destructive)`: as [`World::explode_ext`], and with `createFire`
    /// every position the blast reached that is air over a block that renders solid catches fire on `nextInt(3) == 0` of
    /// `Explosion`'s own unseeded Random (a fireball's explosion).
    #[allow(clippy::too_many_arguments)]
    pub fn explode_full(&mut self, source: Option<u64>, x: f64, y: f64, z: f64, power: f32, destructive: bool, create_fire: bool) {
        let drop_all = std::mem::take(&mut self.explosion_drop_all_next);
        if std::mem::take(&mut self.bedrock_blast_next) {
            self.bedrock_count_blast(x, y, z, power);
        }
        // A blast sets off the TNT minecarts and end crystals it reaches from inside its entity loop, each in turn inside the last: a
        // hundred carts in one pit nest a hundred explosions. The frames of the port are big (entities are moved about by value), a
        // thread's stack (2 MB in a test, 1 MB for a Windows main thread) is not, so every few levels (a level takes about 21 KB: 94 of them 2 MB) the blast goes on on a fresh stack.
        // (The JVM needs about a kilobyte a level; a thousand nested explosions overflow its stack too.)
        const LEVELS_PER_STACK: u32 = 4;
        const STACK_BYTES: usize = 4 << 20;
        // (the server's watchdog names the blast if a tick never ends)
        let note_before = crate::hang_note::set_at(crate::hang_note::Note::Explosion, x.floor() as i32, y.floor() as i32, z.floor() as i32);
        self.explosion_depth += 1;
        if self.explosion_depth.is_multiple_of(LEVELS_PER_STACK) {
            // (the world is not `Send`: it holds `Rc`s and hooks. The thread works alone, the caller waits for it in `join`: nothing
            // else touches the world meanwhile)
            struct WorldPtr(*mut World);
            // SAFETY: see above - the pointer is used by one thread at a time, and the scope ends before `self` is used again
            unsafe impl Send for WorldPtr {}
            impl WorldPtr {
                fn get(&self) -> *mut World {
                    self.0
                }
            }
            let ptr = WorldPtr(self as *mut World);
            std::thread::scope(|s| {
                let joined = std::thread::Builder::new()
                    .name("explosion".into())
                    .stack_size(STACK_BYTES)
                    // SAFETY: as above
                    .spawn_scoped(s, move || unsafe { (*ptr.get()).explode_full_body(source, x, y, z, power, destructive, create_fire, drop_all) })
                    .expect("a thread for the nested explosion")
                    .join();
                if let Err(panic) = joined {
                    std::panic::resume_unwind(panic);
                }
            });
        } else {
            self.explode_full_body(source, x, y, z, power, destructive, create_fire, drop_all);
        }
        self.explosion_depth -= 1;
        crate::hang_note::set(note_before);
    }

    #[allow(clippy::too_many_arguments)]
    fn explode_full_body(&mut self, source: Option<u64>, x: f64, y: f64, z: f64, power: f32, destructive: bool, create_fire: bool, drop_all: bool) {
        let (mut blocks, hurt) = self.explosion_damage_entities(source, x, y, z, power);
        let igniter = self.explosion_source_id(source);
        self.explosion_damage_blocks(&blocks, power, destructive, (x, y, z), drop_all, igniter);
        if create_fire {
            for p in &blocks {
                if self.get_block(p.x, p.y, p.z) == 0 {
                    let below = self.get_block(p.x, p.y - 1, p.z);
                    if block::is_solid_render(below) && self.explosion_random.next_int_bounded(3) == 0 {
                        self.set_block_with_metadata(p.x, p.y, p.z, 51, 0, 3);
                    }
                }
            }
        }
        if !destructive {
            blocks.clear();
        }
        let blocks = blocks.iter().map(|p| (p.x, p.y, p.z)).collect();
        if self.log_changes {
            self.explosions.push_back(ExplosionRecord { x, y, z, power, blocks, velocities: hurt });
            self.entity_notify(EntityEvent::Explosion);
        }
    }

    /// One cell of a blast ray: the cost of the block (`None` for air) as vanilla computes it, in f32 and in this order, and whether the
    /// block may be blown up (a primed TNT minecart as the source: no resistance for a rail or the block under one, and those blocks are
    /// not blown up: `TntMinecartEntity.getBlastResistance / canExplodeBlock`).
    #[inline]
    fn ray_cell(&mut self, bx: i32, by: i32, bz: i32, step: f32) -> (Option<f32>, bool) {
        let id = self.get_block(bx, by, bz);
        let rail_cover = self.cart_blast == Some(true) && (super::vehicles::is_rail(id) || super::vehicles::is_rail(self.get_block(bx, by + 1, bz)));
        // (none for air; else the cost as vanilla computes it, in f32 and in this order)
        let c = (id > 0).then(|| {
            let mut res = if rail_cover { 0.0f32 } else { block::by_id(id).expect("registered").blast_resistance / 5.0f32 };
            // WitherSkullEntity.getBlastResistance: a charged skull caps it at 0.8F but for bedrock and the end blocks
            if self.explosion_charged_skull && id != 7 && id != 119 && id != 120 && !crate::fallback::is_placeholder_block(id) {
                res = res.min(0.8f32);
            }
            (res + 0.3f32) * step
        });
        (c, !rail_cover)
    }

    /// The blast's rays with a dense per-blast table of the cells they cross (SP3-BLAST): every ray starts in the middle, so the rays
    /// cross the same cells again and again, and a cell is looked at (block, resistance, rail cover) once, not once per ray. The set gets
    /// each position once, at the step that first reaches it with strength left: a repeated insert of a key already in the set changes
    /// nothing (no resize, no reordering: the argument of the scan below), so the first insertions are the same sequence of keys as the
    /// scan's, and `insert_absent` is what `insert` does for a key that is not there. `None` (before a single draw) when the power is
    /// outside what the table is sized for: the scan then.
    fn explosion_rays_fast(&mut self, x: f64, y: f64, z: f64, power: f32) -> Option<JavaHashMap<(), BlockPos>> {
        const STEP: f32 = 0.3f32;
        // strength < power * 1.3 (nextFloat < 1), and every step takes at least 0.225 of it: at most `n` steps of 0.3 blocks
        if !(power > 0.0 && power <= 10.0) {
            return None;
        }
        let n = (power * 1.3f32 / (STEP * 0.75f32)).ceil() as i32 + 2;
        let r = (0.3 * n as f64).ceil() as i32 + 2;
        let side = 2 * r + 1;
        let (cx, cy, cz) = (floor_d(x), floor_d(y), floor_d(z));
        // bit 32: seen, 33: has a cost, 34: may be blown up, 35: in the set; low 32 bits: the cost
        const SEEN: u64 = 1 << 32;
        const COST: u64 = 1 << 33;
        const CAN: u64 = 1 << 34;
        const IN_SET: u64 = 1 << 35;
        let mut grid = vec![0u64; (side * side * side) as usize];
        let mut set: JavaHashMap<(), BlockPos> = JavaHashMap::new();
        let range = 16;
        for i in 0..range {
            for j in 0..range {
                for k in 0..range {
                    if !(i == 0 || i == range - 1 || j == 0 || j == range - 1 || k == 0 || k == range - 1) {
                        continue;
                    }
                    let d = |v: i32| (v as f32 / (range as f32 - 1.0f32) * 2.0f32 - 1.0f32) as f64;
                    let (dx, dy, dz) = (d(i), d(j), d(k));
                    let len = (dx * dx + dy * dy + dz * dz).sqrt();
                    let (dx, dy, dz) = (dx / len, dy / len, dz / len);
                    let mut strength = power * (0.7f32 + self.random.next_float() * 0.6f32);
                    let (mut px, mut py, mut pz) = (x, y, z);
                    while strength > 0.0 {
                        let (bx, by, bz) = (floor_d(px), floor_d(py), floor_d(pz));
                        let (ox, oy, oz) = (bx - cx + r, by - cy + r, bz - cz + r);
                        if (ox as u32) < side as u32 && (oy as u32) < side as u32 && (oz as u32) < side as u32 {
                            let idx = ((ox * side + oy) * side + oz) as usize;
                            let mut cell = grid[idx];
                            if cell & SEEN == 0 {
                                let (c, can) = self.ray_cell(bx, by, bz, STEP);
                                cell = SEEN | if can { CAN } else { 0 };
                                if let Some(c) = c {
                                    cell |= COST | c.to_bits() as u64;
                                }
                            }
                            if cell & COST != 0 {
                                strength -= f32::from_bits(cell as u32);
                            }
                            if strength > 0.0 && cell & CAN != 0 && cell & IN_SET == 0 {
                                cell |= IN_SET;
                                set.insert_absent(BlockPos { x: bx, y: by, z: bz }, ());
                            }
                            grid[idx] = cell;
                        } else {
                            // (not reached for the sizes above: a cell outside the table is asked directly)
                            debug_assert!(false, "a blast ray left its table");
                            let (c, can) = self.ray_cell(bx, by, bz, STEP);
                            if let Some(c) = c {
                                strength -= c;
                            }
                            if strength > 0.0 && can {
                                set.insert(BlockPos { x: bx, y: by, z: bz }, ());
                            }
                        }
                        px += dx * STEP as f64;
                        py += dy * STEP as f64;
                        pz += dz * STEP as f64;
                        strength -= STEP * 0.75f32;
                    }
                }
            }
        }
        Some(set)
    }

    /// The blast's rays as vanilla walks them (see `explosion_rays_fast` for the quicker table version of the same walk).
    fn explosion_rays_scan(&mut self, x: f64, y: f64, z: f64, power: f32) -> JavaHashMap<(), BlockPos> {
        let range = 16;
        let mut set: JavaHashMap<(), BlockPos> = JavaHashMap::new();
        for i in 0..range {
            for j in 0..range {
                for k in 0..range {
                    if !(i == 0 || i == range - 1 || j == 0 || j == range - 1 || k == 0 || k == range - 1) {
                        continue;
                    }
                    let d = |v: i32| (v as f32 / (range as f32 - 1.0f32) * 2.0f32 - 1.0f32) as f64;
                    let (dx, dy, dz) = (d(i), d(j), d(k));
                    let len = (dx * dx + dy * dy + dz * dz).sqrt();
                    let (dx, dy, dz) = (dx / len, dy / len, dz / len);
                    let mut strength = power * (0.7f32 + self.random.next_float() * 0.6f32);
                    let (mut px, mut py, mut pz) = (x, y, z);
                    let step = 0.3f32;
                    // A 0.3 step stays in the same block for about three steps. Nothing changes the world during the
                    // rays, so the block (and its resistance) read at the previous step is the block here, and an
                    // insert of the position the previous step inserted changes nothing (an existing key: the value is
                    // replaced, no resize, no reordering). Idea from Lithium's `world.explosions.block_raycast`
                    // (CaffeineMC/lithium, LGPL-3.0); no code taken. PERF.md 10.3.
                    let mut last: Option<(i32, i32, i32, Option<f32>, bool)> = None;
                    let mut last_inserted: Option<(i32, i32, i32)> = None;
                    while strength > 0.0 {
                        let (bx, by, bz) = (floor_d(px), floor_d(py), floor_d(pz));
                        let (cost, can) = match last {
                            Some((lx, ly, lz, c, can)) if (lx, ly, lz) == (bx, by, bz) => (c, can),
                            _ => {
                                let id = self.get_block(bx, by, bz);
                                // a primed TNT minecart as the source: no resistance for a rail or the block under one, and
                                // those blocks are not blown up (`TntMinecartEntity.getBlastResistance / canExplodeBlock`)
                                let rail_cover = self.cart_blast == Some(true) && (super::vehicles::is_rail(id) || super::vehicles::is_rail(self.get_block(bx, by + 1, bz)));
                                // (none for air; else the cost as vanilla computes it, in f32 and in this order)
                                let c = (id > 0).then(|| {
                                    let mut res = if rail_cover { 0.0f32 } else { block::by_id(id).expect("registered").blast_resistance / 5.0f32 };
                                    // WitherSkullEntity.getBlastResistance: a charged skull caps it at 0.8F but for bedrock and the end blocks
                                    if self.explosion_charged_skull && id != 7 && id != 119 && id != 120 && !crate::fallback::is_placeholder_block(id) {
                                        res = res.min(0.8f32);
                                    }
                                    (res + 0.3f32) * step
                                });
                                last = Some((bx, by, bz, c, !rail_cover));
                                (c, !rail_cover)
                            }
                        };
                        if let Some(c) = cost {
                            strength -= c;
                        }
                        if strength > 0.0 && can && last_inserted != Some((bx, by, bz)) {
                            set.insert(BlockPos { x: bx, y: by, z: bz }, ());
                            last_inserted = Some((bx, by, bz));
                        }
                        px += dx * step as f64;
                        py += dy * step as f64;
                        pz += dz * step as f64;
                        strength -= step * 0.75f32;
                    }
                }
            }
        }
        set
    }

    /// `Explosion.damageEntities`: 1352 rays from the faces of a 16^3 grid, each with strength
    /// `power * (0.7 + nextFloat * 0.6)` (World.random) losing `(resistance / 5 + 0.3) * 0.3` per solid block and 0.225
    /// per 0.3 step; the positions reached with strength left, as a `HashSet` (its iteration order is the blast
    /// order). Then every entity within twice the power is hurt and pushed by `(1 - distance) * density`.
    fn explosion_damage_entities(&mut self, source: Option<u64>, x: f64, y: f64, z: f64, power: f32) -> (Vec<BlockPos>, Vec<PlayerVelocity>) {
        let set = match self.explosion_rays_fast(x, y, z, power) {
            Some(set) => set,
            None => self.explosion_rays_scan(x, y, z, power),
        };
        // (a bucket of 9 `ChunkPosition`s becomes a red-black tree bin in JDK 8; `JavaHashMap` keeps its `next` chain order - the root moved
        // to the front, a new node linked after its parent. The tie break by identity hash is reached only for equal hash codes, and no two
        // positions of a blast have one: `8976890 dx + 981131 dy + dz` is not 0 for distances this small; `JavaKey` for `BlockPos` has no
        // identity hash and would panic if it were.)
        let blocks = set.key_list();
        let p = power * 2.0f32;
        let b = Aabb::new(
            floor_d(x - p as f64 - 1.0) as f64,
            floor_d(y - p as f64 - 1.0) as f64,
            floor_d(z - p as f64 - 1.0) as f64,
            floor_d(x + p as f64 + 1.0) as f64,
            floor_d(y + p as f64 + 1.0) as f64,
            floor_d(z + p as f64 + 1.0) as f64,
        );
        let mut hurt_players = Vec::new();
        // (the rays above used what the blast's own source says about blocks - `TntMinecartEntity` / `WitherSkullEntity`'s
        // `getBlastResistance` / `canExplodeBlock`; the blasts it sets off in the loop below (a crystal, another cart, a skull) have
        // sources of their own, so the flags are put away until the loop is done)
        let own_source_flags = (self.cart_blast.take(), std::mem::take(&mut self.explosion_charged_skull));
        // (`Vec3d var37 = getVec3dPool().create(x, y, z)`, the blast's centre)
        self.vec3_pool.create_n(1);
        for id in self.entities_in_box(source, &b) {
            // a part of the ender dragon: `takeDamage` routes the blast to the dragon
            if let Some((did, k)) = super::dragon::dragon_part_of(id) {
                let Some((shape, (px, py, pz))) = super::dragon::part_shape(self, id) else { continue };
                let dist = sqrt_d((px - x) * (px - x) + (py - y) * (py - y) + (pz - z) * (pz - z)) as f64 / p as f64;
                if dist.is_nan() || dist > 1.0 {
                    continue;
                }
                // (getEyeHeight() is 0: the direction is from the part's position)
                let (ex, ey, ez) = (px - x, py - y, pz - z);
                let l = sqrt_d(ex * ex + ey * ey + ez * ez) as f64;
                if l == 0.0 {
                    continue;
                }
                let density = self.block_density(x, y, z, &shape) as f64;
                let impact = (1.0 - dist) * density;
                let damage = ((impact * impact + impact) / 2.0 * 8.0 * p as f64 + 1.0) as i32;
                // (`damageDragon(source)` keeps the explosion's attacker: `Explosion.getSource()`)
                let who = self.attacker_with_looting(explosion_attacker(self.explosion_credit(source)));
                self.dragon_part_take_damage(did, k, super::dragon::DragonDamage::Explosion(who), damage as f32);
                continue;
            }
            let Some(e) = self.entity_map.get(&id) else {
                // A cart this blast set off from inside an earlier blast's damage loop is out of the map while it takes that damage: it
                // is dead (`takeDamage` does nothing) but is pushed all the same by every blast inside its own
                if let Some(k) = self.carts_in_flight.iter().rposition(|c| c.0 == id) {
                    let eb = self.carts_in_flight[k].1.clone();
                    let dist = sqrt_d((eb.x - x) * (eb.x - x) + (eb.y - y) * (eb.y - y) + (eb.z - z) * (eb.z - z)) as f64 / p as f64;
                    if dist.is_nan() || dist > 1.0 {
                        continue;
                    }
                    // (getEyeHeight() of a minecart is 0)
                    let (ex, ey, ez) = (eb.x - x, eb.y + 0.0 - y, eb.z - z);
                    let l = sqrt_d(ex * ex + ey * ey + ez * ez) as f64;
                    if l == 0.0 {
                        continue;
                    }
                    let (nx, ny, nz) = (ex / l, ey / l, ez / l);
                    let density = self.block_density(x, y, z, &eb.shape) as f64;
                    let impact = (1.0 - dist) * density;
                    self.carts_in_flight[k].2.push((nx * impact, ny * impact, nz * impact));
                }
                continue;
            };
            let eb = e.base().clone();
            // getEyeHeight(): a server player's 1.62, a living entity's 0.85 of its height, else 0
            let eye = match e {
                Entity::Player(_) => 1.62f32,
                Entity::PathMob(m) => m.living.eye_height(&m.base),
                Entity::Bat(m) => m.living.eye_height(&m.base),
                _ => 0.0f32,
            };
            let dist = sqrt_d((eb.x - x) * (eb.x - x) + (eb.y - y) * (eb.y - y) + (eb.z - z) * (eb.z - z)) as f64 / p as f64;
            // (Java: `if (dist <= 1.0) { .. }`: an entity at a NaN position - an arrow a piston pushed - takes nothing)
            if dist.is_nan() || dist > 1.0 {
                continue;
            }
            let (ex, ey, ez) = (eb.x - x, eb.y + eye as f64 - y, eb.z - z);
            let l = sqrt_d(ex * ex + ey * ey + ez * ez) as f64;
            if l == 0.0 {
                continue;
            }
            let (nx, ny, nz) = (ex / l, ey / l, ez / l);
            let density = self.block_density(x, y, z, &eb.shape) as f64;
            let impact = (1.0 - dist) * density;
            let damage = ((impact * impact + impact) / 2.0 * 8.0 * p as f64 + 1.0) as i32;
            // Explosion.getSource(): the igniter of a primed TNT (a player, or any other living entity: a skeleton's burning arrow
            // lit it), else a living source itself (a creeper); none otherwise
            let credit = self.explosion_credit(source);
            match self.entity_map.get(&id).expect("entity") {
                Entity::Item(it) => {
                    // ItemEntity.takeDamage (explosions spare only nether stars)
                    let star = it.stack.id == 399;
                    let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) else { unreachable!() };
                    // (ItemEntity.takeDamage: a nether star is immune to an explosive source - before markDamaged)
                    if !star {
                        items::small_take_damage(&mut it.base, &mut it.health, damage as f32);
                    }
                }
                Entity::XpOrb(_) => {
                    let Some(Entity::XpOrb(o)) = self.entity_map.get_mut(&id) else { unreachable!() };
                    items::small_take_damage(&mut o.base, &mut o.health, damage as f32);
                }
                Entity::Player(pl) => {
                    // the player is in the map: hurt a copy of it and put it back
                    let mut p = pl.clone();
                    let dmg = match credit {
                        Some(c) if c.player => super::mining::PlayerDamage::PlayerExplosion { id: c.id, x: c.x, z: c.z },
                        Some(c) => super::mining::PlayerDamage::Explosion { source: Some((c.id, c.x, c.z)) },
                        None => super::mining::PlayerDamage::Explosion { source: None },
                    };
                    self.player_take_damage(&mut p, dmg, damage as f32);
                    self.entity_map.insert(id, Entity::Player(p));
                    // (Vec3d's constructor turns a -0.0 component into 0.0; a vector the pool hands out again keeps it)
                    let new = self.vec3_pool.create();
                    let warm = !new;
                    let z = |v: f64| if v == 0.0 && !warm { 0.0 } else { v };
                    hurt_players.push((id, (z(nx * impact), z(ny * impact), z(nz * impact))));
                }
                // EnderCrystalEntity.takeDamage: it explodes in its turn (inside this explosion's damageEntities)
                Entity::Crystal(_) => {
                    self.crystal_take_damage(id);
                }
                // EnderDragonEntity.takeDamage is false (its parts are hurt in their own entries)
                Entity::PathMob(m) if m.kind == MobKind::EnderDragon => {}
                // DecorationEntity.takeDamage(explosion source): removed, its items dropped unless the blast is a creative
                // player's (the TNT's igniter)
                Entity::Hanging(_) => {
                    let creative = credit.filter(|c| c.player).map(|c| matches!(self.entity_or_ghost(c.id), Some(Entity::Player(p)) if p.abilities.creative_mode));
                    let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&id) else { unreachable!() };
                    self.hanging_take_damage(&mut h, creative);
                    self.entity_map.insert(id, Entity::Hanging(h));
                }
                // any other mob: its `takeDamage` chain with the explosion's attacker (`Explosion.getSource()`: a creeper, or
                // the player who lit a TNT; none for a TNT lit by a dispenser or fire)
                Entity::PathMob(_) => {
                    let who = self.attacker_with_looting(explosion_attacker(credit));
                    let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                    m.living.damage_flags = crate::entity::DamageFlags::EXPLOSIVE;
                    self.pathmob_take_damage_src(&mut m, who, damage as f32, false);
                    self.entity_map.insert(id, Entity::PathMob(m));
                }
                Entity::Bat(_) => {
                    let who = self.attacker_with_looting(explosion_attacker(credit));
                    let Some(Entity::Bat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                    b.living.damage_flags = crate::entity::DamageFlags::EXPLOSIVE;
                    Self::living_take_damage_from(self, &mut b.base, &mut b.living, damage as f32, false, false, Some(&mut b.roosting), who);
                    self.entity_map.insert(id, Entity::Bat(b));
                }
                // MinecartEntity.takeDamage / BoatEntity.takeDamage(explosion source): the swing and the damage; the attacker is
                // the creeper or the igniting player (a creative one breaks it at once)
                Entity::Minecart(_) | Entity::Boat(_) => {
                    // (the igniter stays in the map - the tracker looks the players up when the broken vehicle's drops are added -: a copy
                    // is hurt and put back; one that left the world is the object its ghost holds)
                    let mut igniter = credit.filter(|c| c.player).and_then(|c| match self.entity_map.get(&c.id) {
                        Some(Entity::Player(p)) => Some((c.id, p.clone(), true)),
                        _ => match self.ghosts.get(&c.id) {
                            Some(Entity::Player(p)) => Some((c.id, p.clone(), false)),
                            _ => None,
                        },
                    });
                    match self.entity_map.remove(&id).expect("entity") {
                        Entity::Minecart(mut m) => {
                            self.carts_in_flight.push((id, m.base.clone(), Vec::new()));
                            self.minecart_take_damage_src(&mut m, damage as f32, igniter.as_mut().map(|i| &mut *i.1), super::vehicles::CartHit { fire: false, explosive: true });
                            // the pushes the blasts inside this one gave the cart, before this blast's own
                            let (_, _, pushes) = self.carts_in_flight.pop().expect("the cart in flight");
                            for (dx, dy, dz) in pushes {
                                m.base.velocity_x += dx;
                                m.base.velocity_y += dy;
                                m.base.velocity_z += dz;
                            }
                            self.entity_map.insert(id, Entity::Minecart(m));
                        }
                        Entity::Boat(mut b) => {
                            self.boat_take_damage(&mut b, damage as f32, igniter.as_mut().map(|i| &mut *i.1));
                            self.entity_map.insert(id, Entity::Boat(b));
                        }
                        _ => unreachable!(),
                    }
                    if let Some((ig, p, in_world)) = igniter {
                        if in_world {
                            self.entity_map.insert(ig, Entity::Player(p));
                        } else {
                            self.ghosts.insert(ig, Entity::Player(p));
                        }
                    }
                }
                // SmallFireballEntity / WitherSkullEntity.takeDamage: false (no markDamaged)
                Entity::Fireball(f) if f.small || f.wither => {}
                // ProjectileEntity.takeDamage(explosion source): markDamaged; with a living attacker (`Explosion.getSource()`) the
                // velocity becomes its look vector, the acceleration a tenth of it and it becomes the fireball's shooter; none: false
                Entity::Fireball(_) => {
                    let Some(Entity::Fireball(mut f)) = self.entity_map.remove(&id) else { unreachable!() };
                    match credit {
                        Some(c) => {
                            let look = self.attacker_look_vector(c.id);
                            let nid = self.entity_network_id(c.id);
                            Self::fireball_take_damage(&mut f, Some((c.id, look)), nid);
                        }
                        None => {
                            Self::fireball_take_damage(&mut f, None, 0);
                        }
                    }
                    self.entity_map.insert(id, Entity::Fireball(f));
                }
                // Entity.takeDamage: markDamaged
                _ => self.entity_map.get_mut(&id).expect("entity").base_mut().damaged = true,
            }
            // (an item dropped a moment ago, whose pin by the oracle waits for the server's handling of its addition, takes the push
            // after the pin, as vanilla's order of things)
            // ProtectionEnchantment.modifyExplosionDamage(entity, impact): blast protection on a living entity's equipment
            let push = match self.entity_map.get(&id) {
                Some(Entity::Player(p)) => super::protection::modify_explosion_damage(&p.inventory.armor, impact),
                Some(Entity::PathMob(m)) => super::protection::modify_explosion_damage(&m.living.equipment, impact),
                Some(Entity::Bat(m)) => super::protection::modify_explosion_damage(&m.living.equipment, impact),
                _ => impact,
            };
            if matches!(self.entity_map.get(&id), Some(Entity::Item(_))) {
                self.add_item_velocity(id, nx * push, ny * push, nz * push);
            } else {
                let b = self.entity_map.get_mut(&id).expect("entity").base_mut();
                b.velocity_x += nx * push;
                b.velocity_y += ny * push;
                b.velocity_z += nz * push;
            }
        }
        (self.cart_blast, self.explosion_charged_skull) = own_source_flags;
        (blocks, hurt_players)
    }

    /// `Explosion.damageBlocks(false)`: the sound's two `nextFloat`; then each position in order: a block drops (TNT
    /// does not) with chance `1 / power`, is removed (flags 3), and `onExploded` (TNT primes).
    fn explosion_damage_blocks(&mut self, blocks: &[BlockPos], power: f32, destructive: bool, at: (f64, f64, f64), drop_all: bool, igniter: Option<u64>) {
        // playSound(x, y, z, "random.explode", 4.0F, (1 + (nextFloat - nextFloat) * 0.2) * 0.7)
        let pitch = (1.0f32 + (self.random.next_float() - self.random.next_float()) * 0.2f32) * 0.7f32;
        self.entity_notify(EntityEvent::Sound { name: "random.explode", x: at.0, y: at.1, z: at.2, volume: 4.0f32, pitch, except: None });
        if !destructive {
            return;
        }
        for p in blocks {
            let id = self.get_block(p.x, p.y, p.z);
            if id > 0 {
                // (VOX-GUARD-DEFEND-2: a block the village's ledger took drops nothing, the ledger is where it is; `self.vox` is `None` otherwise)
                let meta = self.get_block_metadata(p.x, p.y, p.z);
                let recorded = self.vox.is_some() && self.vox_menace_blast_record(p.x, p.y, p.z, id, meta);
                if id != 46 && !recorded {
                    self.drop_items_luck(p.x, p.y, p.z, id, meta, crate::bp_ext::explosion::drop_chance(drop_all, power));
                }
                self.set_block_with_metadata(p.x, p.y, p.z, 0, 0, 3);
                if id == 46 {
                    self.tnt_on_exploded(p.x, p.y, p.z, igniter);
                }
            }
        }
    }

    /// RAGDOLL V2: the players and mobs whose box meets `b` (a body's walkers), from the section lists instead of a scan of every entity.
    pub fn ragdoll_walkers_in_box(&self, except: u64, b: &Aabb) -> Vec<u64> {
        self.entities_in_box_of(Some(except), b, section_class::PLAYER | section_class::MOB)
    }

    /// `World.getEntities(except, box)`: every entity whose box meets it, chunk by chunk over the loaded chunks within
    /// 2 blocks, section by section (`WorldChunk.getEntities`' clamping), in list order.
    pub(super) fn entities_in_box(&self, except: Option<u64>, b: &Aabb) -> Vec<u64> {
        self.entities_in_box_of(except, b, section_class::ALL)
    }

    /// [`World::entities_in_box`] restricted to the entities of the class groups in `mask` (a union of
    /// `section_class` bits): exactly the entries of the full result whose entity is in one of those groups
    /// (a dragon's part follows its dragon: group `MOB`), in the same order. For a caller that discards all other kinds.
    pub(super) fn entities_in_box_of(&self, except: Option<u64>, b: &Aabb, mask: u8) -> Vec<u64> {
        let mut out = if mask == section_class::PLAYER {
            let out = self.players_in_box(except, b);
            debug_assert_eq!(out, self.entities_in_box_scan(except, b, mask), "the player slots disagree with the section lists");
            out
        } else {
            self.entities_in_box_scan(except, b, mask)
        };
        // SPECTATOR (extension): a spectator is in no area query (no plate, arrow, blast, push or pickup meets it)
        if self.has_spectator() {
            out.retain(|id| !self.is_spectator_id(*id));
        }
        out
    }

    /// [`World::entities_in_box_of`] for the players: the entries of the `PLAYER` group are in `player_slots` (with the list
    /// each is in), so only those inside the box's chunk and section ranges are looked at, in the order the chunk loop visits
    /// their lists (x outer, z, section) and then their order in the list.
    fn players_in_box(&self, except: Option<u64>, b: &Aabb) -> Vec<u64> {
        if self.player_slots.is_empty() {
            return Vec::new();
        }
        let (x0, x1, z0, z1, y0, y1) = Self::box_section_range(b);
        let mut cand: Vec<(i32, i32, i32, u64)> = Vec::new();
        for &(id, cx, cy, cz) in &self.player_slots {
            if cx >= x0 && cx <= x1 && cz >= z0 && cz <= z1 && cy >= y0 && cy <= y1 && Some(id) != except {
                cand.push((cx, cz, cy, id));
            }
        }
        if cand.len() > 1 {
            // the lists' order: by chunk (x, then z), section, then the position in the list
            cand.sort_by_key(|&(cx, cz, cy, id)| {
                let at = self.entity_sections.get(&(cx, cz)).and_then(|s| s[cy as usize].iter().position(|e| e.id == id));
                (cx, cz, cy, at)
            });
        }
        let mut out = Vec::new();
        for (cx, cz, _, id) in cand {
            if !self.entity_sections.contains_key(&(cx, cz)) || !self.is_chunk_loaded_at(cx, cz) {
                continue;
            }
            if let Some(e) = self.entity_map.get(&id) {
                if e.base().shape.intersects(b) {
                    out.push(id);
                }
            }
        }
        out
    }

    /// The chunk columns (x0..=x1, z0..=z1) and the clamped sections (y0..=y1) `getEntities` visits for a box.
    pub(super) fn box_section_range(b: &Aabb) -> (i32, i32, i32, i32, i32, i32) {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let mut y0 = floor_d((b.min_y - 2.0) / 16.0);
        let mut y1 = floor_d((b.max_y + 2.0) / 16.0);
        if y0 < 0 {
            y0 = 0;
            y1 = y1.max(y0);
        }
        if y1 >= 16 {
            y1 = 15;
            y0 = y0.min(y1);
        }
        (x0, x1, z0, z1, y0, y1)
    }

    /// The chunk loop of [`World::entities_in_box_of`]: every list of the box, the entries in `mask`'s groups.
    fn entities_in_box_scan(&self, except: Option<u64>, b: &Aabb, mask: u8) -> Vec<u64> {
        self.entities_in_box_scan_by(except, b, mask, |_| true, true)
    }

    /// [`World::entities_in_box_of`] keeping only the entities `keep` accepts, for a caller that would filter the list by kind afterwards
    /// (SRV-MOB-MOVE: the list of every mob in a crowded box, built and walked again to find the few zombies or ocelots in it). The same
    /// ids in the same order as filtering the full list by `keep` on the entity in the map: an id that is not in the map (a dragon's
    /// part, a cart taking a blast's damage) is dropped, as such a filter drops it.
    pub(super) fn entities_in_box_of_by(&self, except: Option<u64>, b: &Aabb, mask: u8, keep: impl Fn(&Entity) -> bool) -> Vec<u64> {
        let mut out = self.entities_in_box_scan_by(except, b, mask, keep, false);
        if self.has_spectator() {
            out.retain(|id| !self.is_spectator_id(*id));
        }
        out
    }

    /// [`World::entities_in_box_of_by`] without the list: `f` is called, in the same order, for each entity in the map whose box meets `b` (no `except`, no
    /// dragon parts, no carts; the spectator filter is the caller's: it is for players).
    pub(super) fn for_each_in_box_of(&self, b: &Aabb, mask: u8, mut f: impl FnMut(u64, &Entity)) {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let mut y0 = floor_d((b.min_y - 2.0) / 16.0);
        let mut y1 = floor_d((b.max_y + 2.0) / 16.0);
        if y0 < 0 {
            y0 = 0;
            y1 = y1.max(y0);
        }
        if y1 >= 16 {
            y1 = 15;
            y0 = y0.min(y1);
        }
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                let Some(s) = self.entity_sections.get(&(cx, cz)) else { continue };
                if !s.has_any(mask) || !self.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                for cy in y0 as usize..=y1 as usize {
                    if !s.has(cy, mask) {
                        continue;
                    }
                    for en in &s[cy] {
                        if en.class & mask == 0 {
                            continue;
                        }
                        if let Some(e) = self.entity_map.get(&en.id) {
                            if e.base().shape.intersects(b) {
                                f(en.id, e);
                            }
                        }
                    }
                }
            }
        }
    }

    /// `plain`: the scan of [`World::entities_in_box_scan`] (a dragon's parts, the carts out of the map); otherwise only entities in the
    /// map that `keep` accepts.
    fn entities_in_box_scan_by(&self, except: Option<u64>, b: &Aabb, mask: u8, keep: impl Fn(&Entity) -> bool, plain: bool) -> Vec<u64> {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let mut y0 = floor_d((b.min_y - 2.0) / 16.0);
        let mut y1 = floor_d((b.max_y + 2.0) / 16.0);
        if y0 < 0 {
            y0 = 0;
            y1 = y1.max(y0);
        }
        if y1 >= 16 {
            y1 = 15;
            y0 = y0.min(y1);
        }
        let mut out = Vec::new();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                // (the section lists first: most chunks of a wide box hold no entity, and the loaded test is a second lookup)
                let Some(s) = self.entity_sections.get(&(cx, cz)) else { continue };
                // (a column or list with no entry of the mask contributes nothing: skipped without a walk)
                if !s.has_any(mask) || !self.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                for cy in y0 as usize..=y1 as usize {
                    if !s.has(cy, mask) {
                        continue;
                    }
                    for en in &s[cy] {
                        if en.class & mask == 0 || Some(en.id) == except {
                            continue;
                        }
                        let id = en.id;
                        match self.entity_map.get(&id) {
                            Some(e) => {
                                debug_assert_eq!(section_class::of(e), en.class, "an entity changed its class group");
                                if e.base().shape.intersects(b) {
                                    if keep(e) {
                                        out.push(id);
                                    }
                                    // an ender dragon's parts follow it (`Entity.getParts()`), each if its own box meets the area
                                    if let (true, Entity::PathMob(m)) = (plain, e) {
                                        if let Some(d) = &m.living.dragon {
                                            for (k, part) in d.parts.iter().enumerate() {
                                                if part.shape.intersects(b) {
                                                    out.push(super::dragon::dragon_part_id(id, k));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            // (a cart that is taking an earlier blast's damage is out of the map; it is in the chunk's list all the same)
                            None => {
                                if plain && self.carts_in_flight.iter().any(|c| c.0 == id && c.1.shape.intersects(b)) {
                                    out.push(id);
                                }
                            }
                        }
                    }
                }
            }
        }
        out
    }

    /// `World.getBlockDensity(pos, box)`: the fraction of points on a grid over the box (steps of 1 / (2 * side + 1),
    /// float counters) with a clear ray to `pos`.
    fn block_density(&mut self, x: f64, y: f64, z: f64, b: &Aabb) -> f32 {
        let sx = 1.0 / ((b.max_x - b.min_x) * 2.0 + 1.0);
        let sy = 1.0 / ((b.max_y - b.min_y) * 2.0 + 1.0);
        let sz = 1.0 / ((b.max_z - b.min_z) * 2.0 + 1.0);
        let (mut clear, mut total) = (0, 0);
        let mut a = 0.0f32;
        while a <= 1.0f32 {
            let mut c = 0.0f32;
            while c <= 1.0f32 {
                let mut d = 0.0f32;
                while d <= 1.0f32 {
                    let px = b.min_x + (b.max_x - b.min_x) * a as f64;
                    let py = b.min_y + (b.max_y - b.min_y) * c as f64;
                    let pz = b.min_z + (b.max_z - b.min_z) * d as f64;
                    // (the sample point: `getVec3dPool().create(x, y, z)`)
                    self.vec3_pool.create_n(1);
                    if self.ray_trace((px, py, pz), (x, y, z)).is_none() {
                        clear += 1;
                    }
                    total += 1;
                    d = (d as f64 + sz) as f32;
                }
                c = (c as f64 + sy) as f32;
            }
            a = (a as f64 + sx) as f32;
        }
        clear as f32 / total as f32
    }

    /// `World.rayTrace(from, to, false, false) != null`: block by block from `from` (at most 201 steps after the first
    /// block), each block that can be ray traced tested against its (updated) bounds.
    pub fn ray_trace(&mut self, from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<RayHit> {
        self.ray_trace_ext(from, to, false)
    }

    /// `World.rayTrace(from, to, false, ignoreBlocksWithoutCollision)`: with the flag, a block whose
    /// `getCollisionShape` is null (asked first: it may update the block's bounds) is passed through.
    pub fn ray_trace_ext(&mut self, from: (f64, f64, f64), to: (f64, f64, f64), ignore_no_collision: bool) -> Option<RayHit> {
        self.ray_trace_full(from, to, false, ignore_no_collision)
    }

    /// `World.rayTrace(from, to, allowLiquids, ignoreBlocksWithoutCollision)`: with `allowLiquids`, a source block of
    /// water or lava (metadata 0) can be hit (`LiquidBlock.canRayTrace`).
    pub fn ray_trace_full(&mut self, from: (f64, f64, f64), to: (f64, f64, f64), liquids: bool, ignore_no_collision: bool) -> Option<RayHit> {
        self.ray_trace_mutating(from, to, liquids, ignore_no_collision).0
    }

    /// [`World::ray_trace_full`], also returning what `World.rayTrace` leaves in its `from` vector: the trace steps it along
    /// (`from.x = ...`), so the caller's start vector ends at the last cell boundary reached.
    pub fn ray_trace_mutating(&mut self, from: (f64, f64, f64), to: (f64, f64, f64), liquids: bool, ignore_no_collision: bool) -> (Option<RayHit>, (f64, f64, f64)) {
        let (mut fx, mut fy, mut fz) = from;
        if fx.is_nan() || fy.is_nan() || fz.is_nan() || to.0.is_nan() || to.1.is_nan() || to.2.is_nan() {
            return (None, (fx, fy, fz));
        }
        let (tx, ty, tz) = (floor_d(to.0), floor_d(to.1), floor_d(to.2));
        let (mut bx, mut by, mut bz) = (floor_d(fx), floor_d(fy), floor_d(fz));
        if let Some(h) = self.block_ray_hit_if(bx, by, bz, (fx, fy, fz), to, liquids, ignore_no_collision) {
            return (Some(h), (fx, fy, fz));
        }
        let mut n = 200;
        loop {
            let left = n;
            n -= 1;
            if left < 0 {
                return (None, (fx, fy, fz));
            }
            if fx.is_nan() || fy.is_nan() || fz.is_nan() {
                return (None, (fx, fy, fz));
            }
            if bx == tx && by == ty && bz == tz {
                return (None, (fx, fy, fz));
            }
            let (mut sx, mut sy, mut sz) = (true, true, true);
            let (mut nx, mut ny, mut nz) = (999.0, 999.0, 999.0);
            if tx > bx {
                nx = bx as f64 + 1.0;
            } else if tx < bx {
                nx = bx as f64 + 0.0;
            } else {
                sx = false;
            }
            if ty > by {
                ny = by as f64 + 1.0;
            } else if ty < by {
                ny = by as f64 + 0.0;
            } else {
                sy = false;
            }
            if tz > bz {
                nz = bz as f64 + 1.0;
            } else if tz < bz {
                nz = bz as f64 + 0.0;
            } else {
                sz = false;
            }
            let (mut ax, mut ay, mut az) = (999.0, 999.0, 999.0);
            let (dx, dy, dz) = (to.0 - fx, to.1 - fy, to.2 - fz);
            if sx {
                ax = (nx - fx) / dx;
            }
            if sy {
                ay = (ny - fy) / dy;
            }
            if sz {
                az = (nz - fz) / dz;
            }
            let face;
            if ax < ay && ax < az {
                face = if tx > bx { 4 } else { 5 };
                fx = nx;
                fy += dy * ax;
                fz += dz * ax;
            } else if ay < az {
                face = if ty > by { 0 } else { 1 };
                fx += dx * ay;
                fy = ny;
                fz += dz * ay;
            } else {
                face = if tz > bz { 2 } else { 3 };
                fx += dx * az;
                fy += dy * az;
                fz = nz;
            }
            // (`getVec3dPool().create(from.x, from.y, from.z)` at every step)
            self.vec3_pool.create_n(1);
            bx = floor_d(fx);
            if face == 5 {
                bx -= 1;
            }
            by = floor_d(fy);
            if face == 1 {
                by -= 1;
            }
            bz = floor_d(fz);
            if face == 3 {
                bz -= 1;
            }
            if let Some(h) = self.block_ray_hit_if(bx, by, bz, (fx, fy, fz), to, liquids, ignore_no_collision) {
                return (Some(h), (fx, fy, fz));
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn block_ray_hit_if(&mut self, x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64), liquids: bool, ignore: bool) -> Option<RayHit> {
        if ignore {
            let id = self.get_block(x, y, z);
            if id > 0 && block::by_id(id).is_some() && self.collision_shape(id, x, y, z).is_none() {
                return None;
            }
        }
        self.block_ray_hit(x, y, z, from, to, liquids)
    }

    /// The block at a position: `canRayTrace(metadata, false)` and its `rayTrace` (`updateShape`, then the six face
    /// planes of its bounds).
    fn block_ray_hit(&mut self, x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64), liquids: bool) -> Option<RayHit> {
        let id = self.get_block(x, y, z);
        if id <= 0 {
            return None;
        }
        let props = block::by_id(id)?;
        let meta = self.get_block_metadata(x, y, z);
        // canRayTrace: liquids only with allowLiquids (false here); stairs override it (refused below)
        if (8..=11).contains(&id) {
            // LiquidBlock.canRayTrace: only with allowLiquids and a source (metadata 0); the bounds are the full cube
            if !(liquids && meta == 0) {
                return None;
            }
            let (hit, made) = ray_hit_point_counted(&[0.0, 0.0, 0.0, 1.0, 1.0, 1.0], x, y, z, from, to);
            self.vec3_pool.create_n(made);
            return hit.map(|(face, point)| RayHit { x, y, z, face, point });
        }
        if !props.can_ray_trace {
            return None;
        }
        if block::is_stairs(id) {
            return self.stairs_ray_hit(id, meta, x, y, z, from, to);
        }
        // MovingBlock.updateShape (the moved block's bounds pulled back by the progress), else the block's own
        let bounds: [f64; 6] = if id == 36 { self.moving_ray_bounds(x, y, z, props.shape) } else { self.ray_bounds_for(id, props, meta, x, y, z) };
        let (hit, made) = ray_hit_point_counted(&bounds, x, y, z, from, to);
        self.vec3_pool.create_n(made);
        hit.map(|(face, point)| RayHit { x, y, z, face, point })
    }

    /// The bounds `Block.rayTrace` (`updateShape` first) leaves in the block of id `id` at (x, y, z), whose metadata is `meta`: the arms
    /// of the blocks whose shape depends on their state, `ray_shapes.rs` for the rest. The blocks whose fields vanilla keeps from one
    /// call to the next store them in `block_bounds`.
    fn ray_bounds_for(&mut self, id: i32, props: &block::BlockProps, meta: i32, x: i32, y: i32, z: i32) -> [f64; 6] {
        match self.ray_bounds_opt(id, props, meta, x, y, z) {
            Some(b) => b,
            // a block of ours without a shape arm: its bounds (a full cube by default)
            None if block::is_extension_block(id) => self.block_bounds.get(&id).unwrap_or(props.shape),
            None => panic!("ray tracing through block {id} ({}) is not ported", props.class),
        }
    }

    /// [`World::ray_bounds_for`], `None` for a class whose ray shape is not ported (instead of the panic).
    fn ray_bounds_opt(&mut self, id: i32, props: &block::BlockProps, meta: i32, x: i32, y: i32, z: i32) -> Option<[f64; 6]> {
        let bounds: [f64; 6] = match id {
            // CakeBlock.updateShape: the bites eat into the x side (floats)
            92 => {
                let i = 0.0625f32;
                let w = (1 + meta * 2) as f32 / 16.0f32;
                [w as f64, 0.0, i as f64, (1.0f32 - i) as f64, 0.5, (1.0f32 - i) as f64]
            }
            // VineBlock.updateShape: a thin sheet against each side it grows on (floats), else under a block above
            106 => {
                let (mut v7, mut v8, mut v9, mut v10, mut v11, mut v12) = (1.0f32, 1.0f32, 1.0f32, 0.0f32, 0.0f32, 0.0f32);
                let mut any = meta > 0;
                if meta & 2 != 0 {
                    v10 = v10.max(0.0625f32);
                    (v7, v8, v11, v9, v12) = (0.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 8 != 0 {
                    v7 = v7.min(0.9375f32);
                    (v10, v8, v11, v9, v12) = (1.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 4 != 0 {
                    v12 = v12.max(0.0625f32);
                    (v9, v7, v10, v8, v11) = (0.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if meta & 1 != 0 {
                    v9 = v9.min(0.9375f32);
                    (v12, v7, v10, v8, v11) = (1.0, 0.0, 1.0, 0.0, 1.0);
                    any = true;
                }
                if !any {
                    let above = self.get_block(x, y + 1, z);
                    if above != 0 && block::by_id(above).is_some_and(|b| b.is_cube && b.material.props().blocks_movement) {
                        v8 = v8.min(0.9375f32);
                        (v11, v7, v10, v9, v12) = (1.0, 0.0, 1.0, 0.0, 1.0);
                    }
                }
                [v7 as f64, v8 as f64, v9 as f64, v10 as f64, v11 as f64, v12 as f64]
            }
            // FenceGateBlock.updateShape: a bar across its facing (meta & 3; 0 and 2 run along x)
            107 => {
                if meta & 3 != 2 && meta & 3 != 0 {
                    [0.375, 0.0, 0.0, 0.625, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.375, 1.0, 1.0, 0.625]
                }
            }
            // ChestBlock.updateShape: towards a neighbouring chest of the same block (north, south, west, east first)
            54 | 146 => {
                let (a, b) = (0.0625f32 as f64, 0.9375f32 as f64);
                let h = 0.875f32 as f64;
                if self.get_block(x, y, z - 1) == id {
                    [a, 0.0, 0.0, b, h, b]
                } else if self.get_block(x, y, z + 1) == id {
                    [a, 0.0, a, b, h, 1.0]
                } else if self.get_block(x - 1, y, z) == id {
                    [0.0, 0.0, a, b, h, b]
                } else if self.get_block(x + 1, y, z) == id {
                    [a, 0.0, a, 1.0, h, b]
                } else {
                    [a, 0.0, a, b, h, b]
                }
            }
            // HopperBlock.updateShape: a full cube
            154 => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            // WallBlock.updateShape (Block.rayTrace: no maxY 1.5)
            139 => self.wall_shape(x, y, z),
            // SnowLayerBlock.updateShape: 2 * (1 + layers) / 16 high
            78 => {
                let h = (2 * (1 + (meta & 7))) as f32 / 16.0f32;
                [0.0, 0.0, 0.0, 1.0, h as f64, 1.0]
            }
            // SlabBlock.updateShape
            43 | 125 => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            44 | 126 => {
                if meta & 8 != 0 {
                    [0.0, 0.5, 0.0, 1.0, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.5, 1.0]
                }
            }
            // FenceBlock.updateShape: the post extended to connected sides, 1 high
            85 | 113 => {
                let n = self.fence_connects(id, x, y, z - 1);
                let s = self.fence_connects(id, x, y, z + 1);
                let w = self.fence_connects(id, x - 1, y, z);
                let e = self.fence_connects(id, x + 1, y, z);
                [
                    if w { 0.0 } else { 0.375 },
                    0.0,
                    if n { 0.0 } else { 0.375 },
                    if e { 1.0 } else { 0.625 },
                    1.0,
                    if s { 1.0 } else { 0.625 },
                ]
            }
            // PaneBlock.updateShape (iron bars, glass panes): thin bars towards the connected sides (floats)
            101 | 102 | 202 => {
                let connects = |w: &mut World, bx: i32, bz: i32| {
                    let o = w.get_block(bx, y, bz);
                    block::is_solid_render(o) || o == id || o == 20 || crate::bp_ext::blocks::pane_joins(id, o)
                };
                let (n, s, w, e) = (connects(self, x, z - 1), connects(self, x, z + 1), connects(self, x - 1, z), connects(self, x + 1, z));
                // `bp_pane_post`: a lone pane or bar is drawn as a 2 x 2 pixel post, so the ray trace (aim, dig, hit chips) takes the post too
                // (1.6.4 gives it the full-block cross here)
                let post = !n && !s && !w && !e && self.backports.is(mc_backports::Feature::PanePost);
                let (mut x0, mut x1, mut z0, mut z1) = (0.4375f32, 0.5625f32, 0.4375f32, 0.5625f32);
                if post {
                } else if (!w || !e) && (w || e || n || s) {
                    if w && !e {
                        x0 = 0.0;
                    } else if !w && e {
                        x1 = 1.0;
                    }
                } else {
                    x0 = 0.0;
                    x1 = 1.0;
                }
                if post {
                } else if (!n || !s) && (w || e || n || s) {
                    if n && !s {
                        z0 = 0.0;
                    } else if !n && s {
                        z1 = 1.0;
                    }
                } else {
                    z0 = 0.0;
                    z1 = 1.0;
                }
                [x0 as f64, 0.0, z0 as f64, x1 as f64, 1.0, z1 as f64]
            }
            // TorchBlock.rayTrace: bounds by facing (float arithmetic), then the default
            50 | 75 | 76 => {
                let m = meta & 7;
                let w = 0.15f32;
                let f = |a: f32, b: f32, c: f32, d: f32, e: f32, g: f32| [a as f64, b as f64, c as f64, d as f64, e as f64, g as f64];
                match m {
                    1 => f(0.0, 0.2, 0.5 - w, w * 2.0, 0.8, 0.5 + w),
                    2 => f(1.0 - w * 2.0, 0.2, 0.5 - w, 1.0, 0.8, 0.5 + w),
                    3 => f(0.5 - w, 0.2, 0.0, 0.5 + w, 0.8, w * 2.0),
                    4 => f(0.5 - w, 0.2, 1.0 - w * 2.0, 0.5 + w, 0.8, 1.0),
                    _ => {
                        let w = 0.1f32;
                        f(0.5 - w, 0.0, 0.5 - w, 0.5 + w, 0.6, 0.5 + w)
                    }
                }
            }
            // DoorBlock.rayTrace: updateShape (the combined metadata), then the box it set (the collision box)
            64 | 71 => super::entities::door_shape(self.door_combined_metadata(x, y, z)),
            // BedBlock.updateShape: setDefaultShape (0.5625 high)
            26 => [0.0, 0.0, 0.0, 1.0, 0.5625, 1.0],
            // PortalBlock.updateShape: a thin pane across the axis (float arithmetic)
            90 => {
                let (a, b) = (0.125f32, 0.5f32);
                let f = |v: f32| v as f64;
                if self.get_block(x - 1, y, z) != id && self.get_block(x + 1, y, z) != id {
                    [f(0.5f32 - a), 0.0, f(0.5f32 - b), f(0.5f32 + a), 1.0, f(0.5f32 + b)]
                } else {
                    [f(0.5f32 - b), 0.0, f(0.5f32 - a), f(0.5f32 + b), 1.0, f(0.5f32 + a)]
                }
            }
            // AbstractRailBlock.rayTrace: updateShape (the raw metadata: a powered slope's bit 8 puts it out of 2..5), then the box
            66 | 27 | 28 | 157 => {
                if (2..=5).contains(&meta) {
                    [0.0, 0.0, 0.0, 1.0, 0.625f32 as f64, 1.0]
                } else {
                    [0.0, 0.0, 0.0, 1.0, 0.125f32 as f64, 1.0]
                }
            }
            // AnvilBlock.updateShape: 3/4 wide across its facing (floats)
            145 => {
                if meta & 3 != 3 && meta & 3 != 1 {
                    [0.125f32 as f64, 0.0, 0.0, 0.875f32 as f64, 1.0, 1.0]
                } else {
                    [0.0, 0.0, 0.125f32 as f64, 1.0, 1.0, 0.875f32 as f64]
                }
            }
            // TripwireBlock.updateShape: a band on the ground (bit 2 clear), half a block when suspended, a thin band
            // when attached to a hook (bit 4); (floats, as setShape stores them)
            132 => {
                let (y0, y1) = if meta & 2 == 0 {
                    (0.0f32, 0.09375f32)
                } else if meta & 4 == 0 {
                    (0.0f32, 0.5f32)
                } else {
                    (0.0625f32, 0.15625f32)
                };
                [0.0, y0 as f64, 0.0, 1.0, y1 as f64, 1.0]
            }
            // the VOX bell: its box follows how it hangs
            crate::bp_ext::vox_blocks::BELL => crate::bp_ext::vox_blocks::bell_shape(meta),
            // CUSTOM-ART's Easel and Disc Lathe: full cubes (the separate CRASH-NEWBLOCKS fix gives the same)
            crate::custom_art::EASEL | crate::custom_art::DISC_LATHE | crate::sonar::SONAR => [0.0, 0.0, 0.0, 1.0, 1.0, 1.0],
            _ if RAY_DEFAULT_SHAPE.contains(&id) => self.block_bounds.get(&id).unwrap_or(props.shape),
            // pistons, signs, ladders, levers, plates, buttons, trap doors, stems, ...: `ray_shapes.rs` (stored by it)
            other => self.ray_extra_bounds(other, x, y, z)?,
        };
        if RAY_STORED.contains(&id) {
            self.block_bounds.insert(id, bounds);
        }
        Some(bounds)
    }

    /// The box `ParticleManager.handleBlockMining` places a hit chip in: `getMinX()..getMaxZ()` of the block, which are the fields
    /// the `Block.rayTrace` that found the block left (`updateShape` first; D184) - so the state's box, not the constructor's.
    /// A stair keeps the last of the eight octants its `rayTrace` loop set (7, the upper far corner); a block whose class is not
    /// ported (or a liquid, which a hit never finds) keeps the bounds it had.
    pub fn hit_chip_bounds(&mut self, x: i32, y: i32, z: i32) -> [f64; 6] {
        let id = self.get_block(x, y, z);
        let Some(props) = block::by_id(id).filter(|_| id > 0) else { return [0.0, 0.0, 0.0, 1.0, 1.0, 1.0] };
        let meta = self.get_block_metadata(x, y, z);
        if props.class == "StairsBlock" {
            let b = stairs_octant(7);
            self.block_bounds.insert(id, b);
            return b;
        }
        if (8..=11).contains(&id) {
            return [0.0, 0.0, 0.0, 1.0, 1.0, 1.0];
        }
        if id == 36 {
            return self.moving_ray_bounds(x, y, z, props.shape);
        }
        let kept = self.block_bounds.get(&id).unwrap_or(props.shape);
        self.ray_bounds_opt(id, props, meta, x, y, z).unwrap_or(kept)
    }

    /// `MovingBlock.updateShape(world, x, y, z)` and the bounds it leaves in the block (its fields are shared by every moving block): with a
    /// moving block entity whose moved block is a block other than air or a moving block itself, the moved block's own `updateShape` (at the
    /// moving block's position, its fields kept as for any ray trace) minus the facing times the progress (`1 - progress` when extending);
    /// else the fields as the last call left them. `fresh` is the full cube they start as.
    fn moving_ray_bounds(&mut self, x: i32, y: i32, z: i32, fresh: [f64; 6]) -> [f64; 6] {
        let kept = self.block_bounds.get(&36).unwrap_or(fresh);
        let bounds = match self.lookup_block_entity(x, y, z) {
            super::pistons::Found::Moving(m) => {
                let (moved, mut progress, extending, facing) = {
                    let mb = m.lock().unwrap();
                    (mb.moved_block, mb.get_progress(0.0), mb.extending, mb.facing)
                };
                match block::by_id(moved) {
                    Some(mprops) if moved != 36 => {
                        let meta = self.get_block_metadata(x, y, z);
                        let b = if mprops.class == "StairsBlock" {
                            // StairsBlock.updateShape: the octant its last ray trace or collision left (`stairs_ray_hit`)
                            self.block_bounds.get(&moved).unwrap_or(mprops.shape)
                        } else {
                            let b = self.ray_bounds_for(moved, mprops, meta, x, y, z);
                            // (`var6.updateShape(world, x, y, z)` sets the moved block's own fields: they stay, and its
                            // `getCollisionShape` reads them later, as the moving block's collision box does)
                            if RAY_STORED.contains(&moved) {
                                self.block_bounds.insert(moved, b);
                            }
                            b
                        };
                        if extending {
                            progress = 1.0f32 - progress;
                        }
                        let f = facing as usize;
                        let off = |o: i32| (o as f32 * progress) as f64;
                        [
                            b[0] - off(super::pistons::DX[f]),
                            b[1] - off(super::pistons::DY[f]),
                            b[2] - off(super::pistons::DZ[f]),
                            b[3] - off(super::pistons::DX[f]),
                            b[4] - off(super::pistons::DY[f]),
                            b[5] - off(super::pistons::DZ[f]),
                        ]
                    }
                    _ => kept,
                }
            }
            _ => kept,
        };
        self.block_bounds.insert(36, bounds);
        bounds
    }

    /// `Block.BY_ID[id].updateShape(world, x, y, z)` of a moving block at (x, y, z), as `ArrowEntity.tick` calls it on the cell the arrow
    /// is in, before its in-ground check: the moved block's bounds are set (the piston head's plate stays in `block_bounds`, where the
    /// moving block's collision box reads them when the piston pushes entities).
    pub(super) fn moving_update_shape(&mut self, x: i32, y: i32, z: i32) {
        let fresh = block::by_id(36).map_or([0.0, 0.0, 0.0, 1.0, 1.0, 1.0], |p| p.shape);
        self.moving_ray_bounds(x, y, z, fresh);
    }

    /// `Block.BY_ID[id].updateShape(world, x, y, z)` for the block of id `id` at (x, y, z), without a ray trace (`ArrowEntity.tick`'s):
    /// a moving block's ([`World::moving_update_shape`]), else the block's bounds where they are kept in `block_bounds` (the piston head
    /// too: its plate is what its collision box reads, and the arrow's in-ground test reads that).
    pub(super) fn update_shape_at(&mut self, id: i32, x: i32, y: i32, z: i32) {
        if id == 36 {
            self.moving_update_shape(x, y, z);
        } else if RAY_STORED.contains(&id) {
            if let Some(props) = block::by_id(id) {
                let meta = self.get_block_metadata(x, y, z);
                let b = self.ray_bounds_for(id, props, meta, x, y, z);
                self.block_bounds.insert(id, b);
            }
        }
    }

    /// `StairsBlock.rayTrace`: the eight corner octants are each ray traced as a block of their own (`updateShape` with
    /// `isCorner` and `stairType`), the two octants the stair does not fill (`ROTATIONS`) are dropped, and of the rest
    /// the hit farthest from `to` (strictly more than 0) is the result. Vanilla leaves `isCorner` set and the bounds at
    /// octant 7 (kept in `block_bounds`, where `getCollisionShape` reads it until a collision resets it).
    #[allow(clippy::too_many_arguments)]
    fn stairs_ray_hit(&mut self, id: i32, meta: i32, x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<RayHit> {
        self.block_bounds.insert(id, stairs_octant(7));
        let (hit, made) = stairs_ray_shape_counted(meta, x, y, z, from, to);
        self.vec3_pool.create_n(made);
        hit
    }
}

/// The bounds `StairsBlock.updateShape` gives octant `t` (`isCorner`, `stairType`): half a block in each axis (floats).
fn stairs_octant(t: i32) -> [f64; 6] {
    let h = |k: i32| 0.5f32 * k as f32;
    [
        h(t % 2) as f64,
        h(t / 2 % 2) as f64,
        h(t / 4 % 2) as f64,
        (0.5f32 + h(t % 2)) as f64,
        (0.5f32 + h(t / 2 % 2)) as f64,
        (0.5f32 + h(t / 4 % 2)) as f64,
    ]
}

/// `StairsBlock.rayTrace` for a stair with metadata `meta` at (x, y, z), without the side effect on the shared bounds:
/// the six octants the stair fills are ray traced, the hit farthest from `to` wins. It depends on the metadata only (no
/// neighbour), so the client aims with it too (the missing quarter / half of a stair lets the ray through).
pub fn stairs_ray_shape(meta: i32, x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64)) -> Option<RayHit> {
    stairs_ray_shape_counted(meta, x, y, z, from, to).0
}

/// [`stairs_ray_shape`] and the vectors the original takes from its pool for the eight octant traces.
pub fn stairs_ray_shape_counted(meta: i32, x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64)) -> (Option<RayHit>, usize) {
    const ROTATIONS: [[usize; 2]; 8] = [[2, 6], [3, 7], [2, 3], [6, 7], [0, 4], [1, 5], [0, 1], [4, 5]];
    let mut hits: [Option<Hit>; 8] = [None; 8];
    let mut made = 0;
    for (t, hit) in hits.iter_mut().enumerate() {
        let (h, n) = ray_hit_point_counted(&stairs_octant(t as i32), x, y, z, from, to);
        *hit = h;
        made += n;
    }
    let rot = ROTATIONS[((meta & 3) + if meta & 4 == 4 { 4 } else { 0 }) as usize];
    for r in rot {
        hits[r] = None;
    }
    let mut best = 0.0f64;
    let mut found = None;
    for &(face, p) in hits.iter().flatten() {
        let d = (to.0 - p.0) * (to.0 - p.0) + (to.1 - p.1) * (to.1 - p.1) + (to.2 - p.2) * (to.2 - p.2);
        if d > best {
            best = d;
            found = Some(RayHit { x, y, z, face, point: p });
        }
    }
    (found, made)
}

/// `Block.rayTrace` after `updateShape`: the nearest of the six intersections with the bounds' face planes that lies
/// within the face (relative to the block).
/// The number of vectors the original takes from its `Vec3dPool` for it: `from.add` and `to.add`, one for each
/// of the six plane intersections that exists (`intermediateWith*` before the bounds test), and on a hit `var13.add(x, y, z)` and
/// the `HitResult`'s own copy.
fn ray_hit_point_counted(b: &[f64; 6], x: i32, y: i32, z: i32, from: (f64, f64, f64), to: (f64, f64, f64)) -> (Option<Hit>, usize) {
    let f = (from.0 - x as f64, from.1 - y as f64, from.2 - z as f64);
    let t = (to.0 - x as f64, to.1 - y as f64, to.2 - z as f64);
    let lim = 1.0E-7f32 as f64;
    let inter = |axis: usize, v: f64| -> Option<(f64, f64, f64)> {
        let (d0, d1, d2) = (t.0 - f.0, t.1 - f.1, t.2 - f.2);
        let (d, s) = match axis {
            0 => (d0, f.0),
            1 => (d1, f.1),
            _ => (d2, f.2),
        };
        if d * d < lim {
            return None;
        }
        let k = (v - s) / d;
        if !(k < 0.0) && !(k > 1.0) { Some((f.0 + d0 * k, f.1 + d1 * k, f.2 + d2 * k)) } else { None }
    };
    let in_x = |p: &(f64, f64, f64)| p.1 >= b[1] && p.1 <= b[4] && p.2 >= b[2] && p.2 <= b[5];
    let in_y = |p: &(f64, f64, f64)| p.0 >= b[0] && p.0 <= b[3] && p.2 >= b[2] && p.2 <= b[5];
    let in_z = |p: &(f64, f64, f64)| p.0 >= b[0] && p.0 <= b[3] && p.1 >= b[1] && p.1 <= b[4];
    // the six candidates in vanilla's order; the nearest to `from` wins, ties to the earlier (strict <)
    let raw = [inter(0, b[0]), inter(0, b[3]), inter(1, b[1]), inter(1, b[4]), inter(2, b[2]), inter(2, b[5])];
    let made = raw.iter().flatten().count();
    let cands = [
        raw[0].filter(in_x),
        raw[1].filter(in_x),
        raw[2].filter(in_y),
        raw[3].filter(in_y),
        raw[4].filter(in_z),
        raw[5].filter(in_z),
    ];
    let dist = |p: &(f64, f64, f64)| (p.0 - f.0) * (p.0 - f.0) + (p.1 - f.1) * (p.1 - f.1) + (p.2 - f.2) * (p.2 - f.2);
    // faces: x min 4, x max 5, y min 0, y max 1, z min 2, z max 3
    const FACES: [i32; 6] = [4, 5, 0, 1, 2, 3];
    let mut best: Option<Hit> = None;
    for (i, c) in cands.into_iter().enumerate() {
        let Some(c) = c else { continue };
        if best.is_none_or(|(_, b)| dist(&c) < dist(&b)) {
            best = Some((FACES[i], c));
        }
    }
    let hit = best.map(|(f, p)| (f, (p.0 + x as f64, p.1 + y as f64, p.2 + z as f64)));
    (hit, 2 + made + if hit.is_some() { 2 } else { 0 })
}

/// Blocks whose ray test is the default one on their bounds (no `updateShape` / `rayTrace` / `canRayTrace` override
/// in their class or its superclasses; the bounds may still be mutated state, e.g. by collisions).
/// The blocks whose `updateShape` (ray trace) bounds stay in the block's own fields, which its `getCollisionShape` reads later
/// (`block_bounds`): the pistons' head (34) too, so a moving block's collision box follows the head's last `updateShape`.
const RAY_STORED: [i32; 26] = [78, 43, 44, 125, 126, 85, 113, 101, 102, 50, 75, 76, 92, 139, 107, 154, 54, 146, 90, 66, 27, 28, 157, 145, 132, 34];

const RAY_DEFAULT_SHAPE: [i32; 101] =[200, 203, 201, 204, 1, 2, 3, 4, 5, 6, 7, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 30, 31, 32, 35, 37, 38, 39, 40, 41, 42, 45, 46, 47, 48, 49, 51, 52, 55, 56, 57, 58, 59, 60, 61, 62, 73, 74, 79, 80, 81, 82, 83, 84, 86, 87, 88, 89, 91, 93, 94, 95, 97, 98, 99, 100, 103, 110, 111, 112, 115, 116, 117, 118, 120, 121, 122, 123, 124, 129, 130, 133, 137, 138, 140, 141, 142, 149, 150, 152, 153, 155, 158, 159, 170, 172, 173];


/// SP5: the class-grouped entity box queries return what the plain scan of the section lists returned, in its order.
#[cfg(test)]
mod query_tests {
    use super::*;
    use crate::entity::{ItemEntity, XpOrbEntity};
    use crate::item::ItemStack;
    use crate::nbt::{Nbt, NbtCompound, NbtList};
    use mc_jvm::JString;

    /// The pre-SP5 `entities_in_box`, verbatim (the section lists as ids; the class groups ignored).
    fn reference(w: &World, except: Option<u64>, b: &Aabb) -> Vec<u64> {
        let (x0, x1) = (floor_d((b.min_x - 2.0) / 16.0), floor_d((b.max_x + 2.0) / 16.0));
        let (z0, z1) = (floor_d((b.min_z - 2.0) / 16.0), floor_d((b.max_z + 2.0) / 16.0));
        let mut out = Vec::new();
        for cx in x0..=x1 {
            for cz in z0..=z1 {
                if !w.is_chunk_loaded_at(cx, cz) {
                    continue;
                }
                let Some(s) = w.entity_sections.get(&(cx, cz)) else { continue };
                let mut y0 = floor_d((b.min_y - 2.0) / 16.0);
                let mut y1 = floor_d((b.max_y + 2.0) / 16.0);
                if y0 < 0 {
                    y0 = 0;
                    y1 = y1.max(y0);
                }
                if y1 >= 16 {
                    y1 = 15;
                    y0 = y0.min(y1);
                }
                for list in &s[y0 as usize..=y1 as usize] {
                    for en in list {
                        let id = en.id;
                        if Some(id) == except {
                            continue;
                        }
                        if !w.entity_map.contains_key(&id) && w.carts_in_flight.iter().any(|c| c.0 == id && c.1.shape.intersects(b)) {
                            out.push(id);
                        }
                        if let Some(e) = w.entity_map.get(&id) {
                            if e.base().shape.intersects(b) {
                                out.push(id);
                            }
                        }
                    }
                }
            }
        }
        out
    }

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
        fn f(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * (self.next(1_000_000) as f64 / 1_000_000.0)
        }
    }

    fn pig(id: &str, x: f64, y: f64, z: f64) -> NbtCompound {
        let doubles = |v: &[f64]| {
            let mut l = NbtList::new();
            for &d in v {
                l.add(Nbt::Double(d));
            }
            Nbt::List(l)
        };
        let mut n = NbtCompound::new();
        n.put("id", Nbt::String(JString::from(id)));
        n.put("Pos", doubles(&[x, y, z]));
        n.put("Motion", doubles(&[0.0, 0.0, 0.0]));
        let mut rot = NbtList::new();
        rot.add(Nbt::Float(0.0));
        rot.add(Nbt::Float(0.0));
        n.put("Rotation", Nbt::List(rot));
        n.put("FallDistance", Nbt::Float(0.0));
        n.put("Fire", Nbt::Short(-1));
        n.put("Air", Nbt::Short(300));
        n.put("OnGround", Nbt::Byte(0));
        n.put("Dimension", Nbt::Int(0));
        n.put("Invulnerable", Nbt::Byte(0));
        n.put("PortalCooldown", Nbt::Int(0));
        n.put("Health", Nbt::Short(10));
        n.put("HurtTime", Nbt::Short(0));
        n.put("DeathTime", Nbt::Short(0));
        n.put("AttackTime", Nbt::Short(0));
        n
    }

    fn make(w: &mut World, rng: &mut Lcg, x: f64, y: f64, z: f64) -> Option<Entity> {
        Some(match rng.next(8) {
            0 => Entity::Item(ItemEntity::new(x, y, z, ItemStack::new(1, 1, 0))),
            1 => Entity::XpOrb(XpOrbEntity::new(x, y, z, 3, 1)),
            2 => Entity::Boat(crate::entity::BoatEntity::new(x, y, z, 5)),
            3 => Entity::Minecart(crate::entity::MinecartEntity::new(0, x, y, z, 5)),
            4 => w.read_entity(&pig("Pig", x, y, z))?,
            5 => w.read_entity(&pig("Zombie", x, y, z))?,
            _ => {
                let mut p = w.new_server_player("p", (0, 64, 0), 0, 2);
                p.base.set_position(x, y, z);
                Entity::Player(Box::new(p))
            }
        })
    }

    /// SRV-PERF-4: the monster bit is on exactly the hostile kinds (`is_monster_kind`), next to `MOB`, and `FLEE` is as before.
    #[test]
    fn the_monster_class_bit_is_the_hostile_kinds_only() {
        use crate::entity::MobKind;
        let mut w = World::new(true);
        for k in [
            MobKind::Chicken, MobKind::Pig, MobKind::Cow, MobKind::Sheep, MobKind::Zombie, MobKind::Skeleton, MobKind::Creeper, MobKind::Spider, MobKind::Squid, MobKind::Slime,
            MobKind::MagmaCube, MobKind::Enderman, MobKind::MushroomCow, MobKind::Wolf, MobKind::Horse, MobKind::Villager, MobKind::IronGolem, MobKind::SnowGolem, MobKind::ZombiePigman,
            MobKind::Ghast, MobKind::Blaze, MobKind::EnderDragon, MobKind::Witch, MobKind::Ocelot, MobKind::Silverfish, MobKind::CaveSpider, MobKind::Wither,
        ] {
            let c = section_class::of(&Entity::PathMob(Box::new(w.new_animal(k, 0.5, 64.0, 0.5))));
            assert_eq!(c & section_class::MONSTER != 0, crate::world::targets::is_monster_kind(k), "{k:?}");
            assert_eq!(c & section_class::FLEE != 0, matches!(k, MobKind::Zombie | MobKind::ZombiePigman | MobKind::Ocelot), "{k:?}");
            assert_eq!(c & section_class::MOB, section_class::MOB, "{k:?}");
            assert_eq!(c & !(section_class::MOB | section_class::FLEE | section_class::MONSTER), 0, "{k:?}");
        }
    }

    #[test]
    fn the_class_grouped_box_queries_equal_a_scan_of_the_section_lists_in_order() {
        let mut w = World::new(true);
        for cx in -4..4 {
            for cz in -4..4 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        let mut rng = Lcg(7);
        let mut ids: Vec<u64> = Vec::new();
        let mut classes = 0u8;
        let mut total = 0;
        for round in 0..6 {
            // add
            for _ in 0..120 {
                let (x, y, z) = (rng.f(-64.0, 64.0), rng.f(-20.0, 330.0), rng.f(-64.0, 64.0));
                if let Some(e) = make(&mut w, &mut rng, x, y, z) {
                    classes |= section_class::of(&e);
                    w.add_loaded_entity(e);
                    ids.push(w.next_entity_id);
                }
            }
            // move some across sections and chunks (`tick_entity_unforced`: the section bookkeeping of a move)
            for &id in &ids {
                if rng.next(3) == 0 && w.entity_map.contains_key(&id) {
                    let (x, y, z) = (rng.f(-64.0, 64.0), rng.f(-20.0, 330.0), rng.f(-64.0, 64.0));
                    let b = w.entity_map.get_mut(&id).unwrap().base_mut();
                    b.set_position(x, y, z);
                    w.tick_entity_unforced(id);
                }
            }
            // remove some
            for &id in &ids {
                if rng.next(5) == 0 && w.entity_map.contains_key(&id) {
                    w.remove_entity_now(id);
                }
            }
            // every entry's group is its entity's group
            for s in w.entity_sections.values() {
                assert!(s.unions_are_exact(), "round {round}: the class unions of a column");
                for list in s.iter() {
                    for en in list {
                        if let Some(e) = w.entity_map.get(&en.id) {
                            assert_eq!(en.class, section_class::of(e), "round {round}");
                        }
                    }
                }
            }
            let mut asked = 0;
            for _ in 0..400 {
                let (x, y, z) = (rng.f(-80.0, 80.0), rng.f(-30.0, 340.0), rng.f(-80.0, 80.0));
                let (dx, dy, dz) = (rng.f(0.1, 40.0), rng.f(0.1, 60.0), rng.f(0.1, 40.0));
                let b = Aabb::new(x, y, z, x + dx, y + dy, z + dz);
                let except = if rng.next(4) == 0 && !ids.is_empty() { Some(ids[rng.next(ids.len() as u64) as usize]) } else { None };
                let all = reference(&w, except, &b);
                assert_eq!(w.entities_in_box(except, &b), all, "round {round} box {b:?}");
                asked += all.len();
                let items: Vec<u64> = reference(&w, None, &b).into_iter().filter(|id| matches!(w.entity_map.get(id), Some(Entity::Item(_)))).collect();
                assert_eq!(w.items_in_box(&b), items, "round {round} items box {b:?}");
                for mask in [section_class::PLAYER, section_class::MOB, section_class::BOAT, section_class::MINECART, section_class::ITEM, section_class::MONSTER, section_class::FLEE | section_class::MONSTER, section_class::MOB | section_class::BOAT, section_class::PLAYER | section_class::MOB | section_class::BOAT | section_class::MINECART, section_class::OTHER] {
                    let want: Vec<u64> = all.iter().copied().filter(|id| w.entity_map.get(id).is_some_and(|e| section_class::of(e) & mask != 0)).collect();
                    assert_eq!(w.entities_in_box_of(except, &b, mask), want, "round {round} mask {mask} box {b:?}");
                }
            }
            total += asked;
        }
        assert!(total > 500, "the boxes found entities ({total})");
        // items, minecarts, boats and the two mob kinds were all in the world (a mob needs read_entity to succeed)
        assert!(classes & section_class::ITEM != 0 && classes & section_class::BOAT != 0 && classes & section_class::MINECART != 0 && classes & section_class::OTHER != 0 && classes & section_class::MOB != 0 && classes & section_class::PLAYER != 0, "{classes:#b}");
    }
}

#[cfg(test)]
mod blast_ray_tests {
    use super::*;
    use mc_jvm::JavaRandom;

    struct Lcg(u64);
    impl Lcg {
        fn next(&mut self, n: u64) -> u64 {
            self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (self.0 >> 33) % n
        }
    }

    /// A world of random solid / soft / air blocks (a few chunks, some cells left unloaded on one side).
    fn world(rng: &mut Lcg, density: u64) -> World {
        let mut w = World::new(true);
        for cx in -4..4 {
            for cz in -4..4 {
                let mut c = crate::chunk::Chunk::empty(cx, cz);
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..48 {
                            if rng.next(100) < density {
                                // stone, dirt, obsidian, water, glass, rails, a plant, a chest
                                let id = [1, 3, 49, 9, 20, 66, 31, 54, 7][rng.next(9) as usize];
                                c.set_block(x, y, z, id, 0, false);
                            }
                        }
                    }
                }
                w.insert_chunk(c);
            }
        }
        w
    }

    #[test]
    fn the_cell_table_rays_give_the_scans_set_and_draws() {
        let mut rng = Lcg(11);
        for round in 0..12 {
            let mut w = world(&mut rng, [0, 5, 30, 60][round % 4]);
            w.cart_blast = [None, Some(true), Some(false)][round % 3];
            w.explosion_charged_skull = round % 5 == 4;
            for k in 0..6 {
                let power = [0.5f32, 1.0, 3.0, 4.0, 5.0, 6.0, 7.0, 10.0, 0.1][(round + k) % 9];
                let (x, y, z) = (rng.next(40) as f64 - 20.0 + 0.5, 4.0 + rng.next(30) as f64 + 0.25 * k as f64, rng.next(40) as f64 - 20.0 + 0.1);
                let seed = rng.next(1 << 40) as i64;
                w.random = std::rc::Rc::new(JavaRandom::new(seed));
                let fast = w.explosion_rays_fast(x, y, z, power).expect("a power the table covers");
                let after_fast = (w.random.next_int(), w.random.next_int());
                w.random = std::rc::Rc::new(JavaRandom::new(seed));
                let scan = w.explosion_rays_scan(x, y, z, power);
                let after_scan = (w.random.next_int(), w.random.next_int());
                assert_eq!(fast.key_list(), scan.key_list(), "round {round} power {power} at {x} {y} {z}");
                assert_eq!(after_fast, after_scan, "World.random after the rays");
            }
        }
    }

    #[test]
    fn a_power_outside_the_table_takes_the_scan() {
        let mut w = world(&mut Lcg(3), 20);
        for power in [0.0f32, -1.0, 10.5, 100.0, f32::NAN, f32::INFINITY] {
            assert!(w.explosion_rays_fast(0.5, 20.5, 0.5, power).is_none(), "{power}");
        }
    }
}
