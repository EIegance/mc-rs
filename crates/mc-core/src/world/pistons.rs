//! Pistons, bug-for-bug: the server's block events (`ServerWorld.addBlockEvent` / `doBlockEvents`), the piston base's
//! `checkExtended` / `doEvent` / push (`PistonBaseBlock`), the piston head (`PistonHeadBlock`), the moving block
//! (`MovingBlock`) and its block entity (`MovingBlockEntity`) with the world's block-entity bookkeeping it needs:
//! `World.getBlockEntity` / `setBlockEntity` / `removeBlockEntity` with the ticking list, the pending list and the
//! removed flags, and the block-entity phase of `World.tickEntities`.
//!
//! Only moving blocks are kept in the world's ticking lists: the other block entities do nothing when ticked (see
//! `World::check_block_entity_ticks`) and nothing sets or removes them while block entities tick (refused).
//!
//! Entities a moving block pushes run `Entity.move` as their own tick does, with what it meets on the way (cactus, fire, nether and end portal
//! blocks, the fizz of a burning one put out).
//!
//! Not ported (panics): an ender crystal put out or in an end portal block while pushed, stairs,
//! panes and fences being moved (their collision boxes are several), `Block.dropItems` of a moving block whose
//! block has no drop rule.

use super::*;
use crate::block_entity::{BlockEntity, MovingBlockEntity, MovingRef};
use crate::chunk::BlockPos;
use crate::entity::Aabb;
use std::sync::Arc;

/// `Directions.X_OFFSET`, `Y_OFFSET`, `Z_OFFSET` (down, up, north, south, west, east) and `OPPOSITE`.
pub(super) const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
pub(super) const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
pub(super) const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];
const OPPOSITE: [i32; 6] = [1, 0, 3, 2, 5, 4];

const STICKY_PISTON: i32 = 29;
const PISTON: i32 = 33;
const PISTON_HEAD: i32 = 34;
const MOVING_BLOCK: i32 = 36;

/// What a piston's `Entity.move` meant for a thrown item, an arrow, a fireball or an eye of ender: a nether portal block marks it, the end
/// portal block changes its dimension (the transfer is queued, the old object is removed), a cactus or fire is `Entity.takeDamage` (marks it
/// damaged, if `hurts`), a burning one put out plays `random.fizz` from its own Random.
macro_rules! piston_plain_after {
    ($world:ident, $variant:ident, $e:ident, $ops:expr, $fizz:expr, $hurts:expr, $lx:expr, $lz:expr) => {{
        let mut hurt = false;
        let mut crossed = false;
        for op in $ops {
            match op {
                crate::entity::HazardOp::Portal => $e.base.on_portal_block_collision($lx, $lz),
                crate::entity::HazardOp::EndPortal => {
                    crossed = true;
                    break;
                }
                _ => hurt = true,
            }
        }
        if hurt && $hurts {
            $e.base.damaged |= !$e.base.invulnerable;
        }
        if crossed {
            $world.queue_end_portal_change(crate::entity::Entity::$variant($e.clone()));
            $e.base.removed = true;
        } else if $fizz {
            let pitch = 1.6f32 + ($e.random.next_float() - $e.random.next_float()) * 0.4f32;
            let (sx, sy, sz) = ($e.base.x, $e.base.y - $e.base.eye_height as f64, $e.base.z);
            // (the client's copy of a moving piston block is `quiet_neighbors`: `Entity.playSound` is silent there)
            if !$world.quiet_neighbors {
                $world.entity_notify(EntityEvent::Sound { name: "random.fizz", x: sx, y: sy, z: sz, volume: 0.7f32, pitch, except: None });
            }
        }
    }};
}

/// `BlockEvent` (equal when every field is).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockEvent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub block: i32,
    pub kind: i32,
    pub data: i32,
}

/// What `World.getBlockEntity` found.
pub(super) enum Found {
    None,
    Moving(MovingRef),
    /// A chest, spawner, dispenser or furnace (in the chunk's map).
    Other,
}

fn at(m: &MovingRef, x: i32, y: i32, z: i32) -> bool {
    let b = m.lock().unwrap();
    !b.removed && b.x == x && b.y == y && b.z == z
}

impl World {
    // ---- block events

    /// `ServerWorld.addBlockEvent`: queued on the next queue unless an equal event is already there.
    pub fn add_block_event(&mut self, x: i32, y: i32, z: i32, block: i32, kind: i32, data: i32) {
        let e = BlockEvent { x, y, z, block, kind, data };
        let q = &mut self.block_events[self.block_event_index];
        if q.contains(&e) {
            return;
        }
        q.push(e);
    }

    /// `World.addBlockEvent` on a client (`handleBlockEvent`, packet 54): the block's `doEvent` at once, as the server runs it but
    /// without asking whether a piston should move (the server did) and without telling the blocks around. Pistons make their moving
    /// blocks (the block entities the server never sends); a chest keeps its viewers for the lid. True when the event was understood.
    pub fn client_block_event(&mut self, x: i32, y: i32, z: i32, block: i32, kind: i32, data: i32) -> bool {
        if block <= 0 {
            return false;
        }
        let quiet = std::mem::replace(&mut self.quiet_neighbors, true);
        let done = match block {
            STICKY_PISTON | PISTON => {
                self.piston_do_event(block, x, y, z, kind, data);
                true
            }
            // BlockWithBlockEntity.doEvent: the block entity that is at the place gets it, whatever block the packet names
            54 | 146 | 130 | 52 => {
                self.block_entity_do_event(x, y, z, kind, data);
                true
            }
            _ => false,
        };
        self.quiet_neighbors = quiet;
        done
    }

    /// The block-entity phase of `World.tickEntities` on a client: the moving blocks of the pistons advance and finish.
    pub fn client_tick_block_entities(&mut self) {
        let quiet = std::mem::replace(&mut self.quiet_neighbors, true);
        self.client_tick_list();
        if !(self.moving_list.is_empty() && self.moving_pending.is_empty()) {
            self.tick_block_entities(false);
        }
        self.quiet_neighbors = quiet;
    }

    /// `ServerWorld.doBlockEvents`: while the current queue has events, switch queues and run them in order (their
    /// own events go to the other queue, run next round).
    pub(super) fn do_block_events(&mut self) {
        while !self.block_events[self.block_event_index].is_empty() {
            let i = self.block_event_index;
            self.block_event_index ^= 1;
            let list = std::mem::take(&mut self.block_events[i]);
            for e in list {
                // an event that happened goes to the players within 64 (BlockEventPacket)
                if self.do_block_event(e) {
                    self.entity_notify(EntityEvent::BlockEvent { x: e.x, y: e.y, z: e.z, block: e.block, kind: e.kind, data: e.data });
                }
            }
        }
    }

    /// `ServerWorld.doBlockEvent`: only if the block is still there; `Block.doEvent` (pistons only so far).
    fn do_block_event(&mut self, e: BlockEvent) -> bool {
        if self.get_block(e.x, e.y, e.z) != e.block {
            return false;
        }
        match e.block {
            STICKY_PISTON | PISTON => self.piston_do_event(e.block, e.x, e.y, e.z, e.kind, e.data),
            // NoteBlock.doEvent: the sound (3.0F volume, pitch 2^((note - 12) / 12)); the particle is the clients' only
            25 => {
                let pitch = mc_jvm::java_math::pow(2.0, (e.data - 12) as f64 / 12.0) as f32;
                let name = match e.kind {
                    1 => "note.bd",
                    2 => "note.snare",
                    3 => "note.hat",
                    4 => "note.bassattack",
                    _ => "note.harp",
                };
                self.entity_notify(EntityEvent::Sound { name, x: e.x as f64 + 0.5, y: e.y as f64 + 0.5, z: e.z as f64 + 0.5, volume: 3.0f32, pitch, except: None });
                true
            }
            54 | 146 => self.chest_do_event(e.x, e.y, e.z, e.kind, e.data),
            // MobSpawnerBlockEntity.doEvent: only a client's spawner reacts to event 1
            52 => false,
            130 => self.ender_chest_do_event(e.x, e.y, e.z, e.kind, e.data),
            // a block of ours: `Block.doEvent` returns false
            other if block::is_extension_block(other) => false,
            other => panic!("Block.doEvent of block {other} not ported yet"),
        }
    }

    // ---- the piston base

    /// `PistonBaseBlock.onAdded`: with no block entity there, `checkExtended`.
    pub(super) fn piston_on_added(&mut self, x: i32, y: i32, z: i32) {
        if matches!(self.lookup_block_entity(x, y, z), Found::None) {
            self.piston_check_extended(x, y, z);
        }
    }

    /// `PistonBaseBlock.checkExtended`: a piston that should extend (and can) or retract queues a block event.
    pub(super) fn piston_check_extended(&mut self, x: i32, y: i32, z: i32) {
        let id = self.get_block(x, y, z);
        let m = self.get_block_metadata(x, y, z);
        let f = m & 7;
        // (`f != 7`: the sentinel of the original; a direction past the six - 6 as well, from `/setblock piston 14` or an edited chunk - would index
        // the facing tables out of range, an ArrayIndexOutOfBounds of vanilla that ends the tick: such a piston does nothing)
        if f >= 6 {
            return;
        }
        let should = self.piston_should_extend(x, y, z, f);
        let extended = m & 8 != 0;
        if should && !extended {
            if self.piston_can_extend(x, y, z, f) {
                self.add_block_event(x, y, z, id, 0, f);
            }
        } else if !should && extended {
            self.set_block_metadata(x, y, z, f, 2);
            self.add_block_event(x, y, z, id, 1, f);
        }
    }

    /// `PistonBaseBlock.doEvent(world, x, y, z, type, data)`: type 0 extends (pushing), 1 retracts (a sticky
    /// piston pulls the block two away). Returns whether the event is sent on to clients.
    fn piston_do_event(&mut self, id: i32, x: i32, y: i32, z: i32, kind: i32, data: i32) -> bool {
        // (a block event of a piston with a direction past the six, queued before the guard of `piston_check_extended` or by a stale event)
        if !(0..6).contains(&data) {
            return false;
        }
        // (a client does not ask whether the piston should: it was told it did)
        if !self.is_multiplayer {
            let should = self.piston_should_extend(x, y, z, data);
            if should && kind == 1 {
                self.set_block_metadata(x, y, z, data | 8, 2);
                return false;
            }
            if !should && kind == 0 {
                return false;
            }
        }
        let d = data as usize;
        if kind == 0 {
            if !self.piston_push(id, x, y, z, data) {
                return false;
            }
            self.set_block_metadata(x, y, z, data | 8, 2);
            // playSound(x + 0.5, y + 0.5, z + 0.5, "tile.piston.out", 0.5F, random.nextFloat() * 0.25F + 0.6F)
            let pitch = self.random.next_float() * 0.25f32 + 0.6f32;
            self.piston_sound("tile.piston.out", x, y, z, pitch);
        } else if kind == 1 {
            let (fx, fy, fz) = (x + DX[d], y + DY[d], z + DZ[d]);
            if let Found::Moving(m) = self.lookup_block_entity(fx, fy, fz) {
                self.moving_finish(&m);
            }
            self.set_block_with_metadata(x, y, z, MOVING_BLOCK, data, 3);
            self.set_moving_block_entity(x, y, z, MovingBlockEntity::create(id, data, data, false, true));
            // (a sticky piston that pulls a block advances x / y / z to the cell of that block before the sound below: vanilla
            // plays "tile.piston.in" there)
            let (mut sx, mut sy, mut sz) = (x, y, z);
            if id == STICKY_PISTON {
                let (x2, y2, z2) = (x + DX[d] * 2, y + DY[d] * 2, z + DZ[d] * 2);
                let mut b = self.get_block(x2, y2, z2);
                let mut meta = self.get_block_metadata(x2, y2, z2);
                let mut finished = false;
                if b == MOVING_BLOCK {
                    if let Found::Moving(m) = self.lookup_block_entity(x2, y2, z2) {
                        let (facing, extending) = {
                            let mb = m.lock().unwrap();
                            (mb.facing, mb.extending)
                        };
                        if facing == data && extending {
                            self.moving_finish(&m);
                            let mb = m.lock().unwrap();
                            b = mb.moved_block;
                            meta = mb.moved_metadata;
                            finished = true;
                        }
                    }
                }
                let keep = finished
                    || b <= 0
                    || !self.piston_can_move(b, x2, y2, z2, false)
                    || block::by_id(b).expect("registered").piston_move_behavior != 0 && b != PISTON && b != STICKY_PISTON;
                if keep {
                    if !finished {
                        self.set_block_with_metadata(fx, fy, fz, 0, 0, 3);
                    }
                } else {
                    (sx, sy, sz) = (fx, fy, fz);
                    self.set_block_with_metadata(fx, fy, fz, MOVING_BLOCK, meta, 3);
                    self.set_moving_block_entity(fx, fy, fz, MovingBlockEntity::create(b, meta, data, false, false));
                    self.set_block_with_metadata(x2, y2, z2, 0, 0, 3);
                }
            } else {
                self.set_block_with_metadata(fx, fy, fz, 0, 0, 3);
            }
            // playSound(x + 0.5, y + 0.5, z + 0.5, "tile.piston.in", 0.5F, random.nextFloat() * 0.15F + 0.6F)
            let pitch = self.random.next_float() * 0.15f32 + 0.6f32;
            self.piston_sound("tile.piston.in", sx, sy, sz, pitch);
        }
        true
    }

    /// `World.playSound(x + 0.5, y + 0.5, z + 0.5, name, 0.5F, pitch)` of a piston. On a server it is heard (packet 62 to the
    /// players around). On a client the 6-argument call only reaches the client's empty listener (`WorldRenderer.playSound`), so
    /// the client's copy of the event (`quiet_neighbors`) is silent; the caller has already drawn the pitch either way.
    fn piston_sound(&mut self, name: &'static str, x: i32, y: i32, z: i32, pitch: f32) {
        if self.quiet_neighbors {
            return;
        }
        self.entity_notify(EntityEvent::Sound { name, x: x as f64 + 0.5, y: y as f64 + 0.5, z: z as f64 + 0.5, volume: 0.5f32, pitch, except: None });
    }

    /// `PistonBaseBlock.push`: finds the end of the line of up to 12 movable blocks (breaking a breakable one at the
    /// end), then turns each, from the far end back to the piston, into a moving block (the piston itself becomes
    /// the head), then updates the neighbours of each vacated position.
    fn piston_push(&mut self, id: i32, x: i32, y: i32, z: i32, dir: i32) -> bool {
        let d = dir as usize;
        let sticky = id == STICKY_PISTON;
        let (mut ax, mut ay, mut az) = (x + DX[d], y + DY[d], z + DZ[d]);
        let mut n = 0;
        while n < 13 {
            if ay <= self.bounds.min_y || ay >= self.bounds.max_y - 1 {
                return false;
            }
            let b = self.get_block(ax, ay, az);
            if b == 0 {
                break;
            }
            if !self.piston_can_move(b, ax, ay, az, true) {
                return false;
            }
            if block::by_id(b).expect("registered").piston_move_behavior != 1 {
                if n == 12 {
                    return false;
                }
                ax += DX[d];
                ay += DY[d];
                az += DZ[d];
                n += 1;
            } else {
                let meta = self.get_block_metadata(ax, ay, az);
                // (`Block.dropBlockAsItem` does nothing on a client)
                if !self.is_multiplayer {
                    self.drop_items(ax, ay, az, b, meta);
                }
                self.set_block_with_metadata(ax, ay, az, 0, 0, 3);
                break;
            }
        }
        let (ex, ey, ez) = (ax, ay, az);
        let mut blocks = [0i32; 13];
        let mut count = 0;
        while (ax, ay, az) != (x, y, z) {
            let (px, py, pz) = (ax - DX[d], ay - DY[d], az - DZ[d]);
            let pid = self.get_block(px, py, pz);
            let pmeta = self.get_block_metadata(px, py, pz);
            if pid == id && (px, py, pz) == (x, y, z) {
                let m = dir | if sticky { 8 } else { 0 };
                self.set_block_with_metadata(ax, ay, az, MOVING_BLOCK, m, 4);
                self.set_moving_block_entity(ax, ay, az, MovingBlockEntity::create(PISTON_HEAD, m, dir, true, false));
            } else {
                self.set_block_with_metadata(ax, ay, az, MOVING_BLOCK, pmeta, 4);
                self.set_moving_block_entity(ax, ay, az, MovingBlockEntity::create(pid, pmeta, dir, true, false));
            }
            blocks[count] = pid;
            count += 1;
            (ax, ay, az) = (px, py, pz);
        }
        let (mut cx, mut cy, mut cz) = (ex, ey, ez);
        let mut k = 0;
        while (cx, cy, cz) != (x, y, z) {
            let (px, py, pz) = (cx - DX[d], cy - DY[d], cz - DZ[d]);
            self.update_neighbors(px, py, pz, blocks[k]);
            k += 1;
            (cx, cy, cz) = (px, py, pz);
        }
        true
    }

    // ---- the piston head

    /// `PistonHeadBlock.neighborChanged`: without its piston behind it the head is removed, else the piston is told.
    pub(super) fn piston_head_neighbor_changed(&mut self, x: i32, y: i32, z: i32, neighbor: i32) {
        let f = (self.get_block_metadata(x, y, z) & 7) as usize;
        let (bx, by, bz) = (x - DX[f], y - DY[f], z - DZ[f]);
        let b = self.get_block(bx, by, bz);
        if b != PISTON && b != STICKY_PISTON {
            self.set_block_with_metadata(x, y, z, 0, 0, 3);
        } else {
            let _ = neighbor;
            self.piston_check_extended(bx, by, bz);
        }
    }

    /// `PistonHeadBlock.onRemoved`: an extended piston behind the head drops and is removed.
    pub(super) fn piston_head_on_removed(&mut self, x: i32, y: i32, z: i32, meta: i32) {
        let o = OPPOSITE[(meta & 7) as usize] as usize;
        let (bx, by, bz) = (x + DX[o], y + DY[o], z + DZ[o]);
        let b = self.get_block(bx, by, bz);
        if b == PISTON || b == STICKY_PISTON {
            let m = self.get_block_metadata(bx, by, bz);
            if m & 8 != 0 {
                self.drop_items(bx, by, bz, b, m);
                self.set_block_with_metadata(bx, by, bz, 0, 0, 3);
            }
        }
    }

    /// `PistonHeadBlock.addCollisions`: two boxes by facing (each added if it meets `b`); the bounds end as a full cube.
    pub(super) fn head_collisions(&mut self, x: i32, y: i32, z: i32, b: &Aabb, out: &mut Vec<Aabb>) {
        let meta = self.get_block_metadata(x, y, z);
        let shapes: [[f64; 6]; 2] = match meta & 7 {
            0 => [[0.0, 0.0, 0.0, 1.0, 0.25, 1.0], [0.375, 0.25, 0.375, 0.625, 1.0, 0.625]],
            1 => [[0.0, 0.75, 0.0, 1.0, 1.0, 1.0], [0.375, 0.0, 0.375, 0.625, 0.75, 0.625]],
            2 => [[0.0, 0.0, 0.0, 1.0, 1.0, 0.25], [0.25, 0.375, 0.25, 0.75, 0.625, 1.0]],
            3 => [[0.0, 0.0, 0.75, 1.0, 1.0, 1.0], [0.25, 0.375, 0.0, 0.75, 0.625, 0.75]],
            4 => [[0.0, 0.0, 0.0, 0.25, 1.0, 1.0], [0.375, 0.25, 0.25, 0.625, 0.75, 1.0]],
            5 => [[0.75, 0.0, 0.0, 1.0, 1.0, 1.0], [0.0, 0.375, 0.25, 0.75, 0.625, 0.75]],
            _ => {
                self.block_bounds.insert(PISTON_HEAD, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
                return;
            }
        };
        for s in shapes {
            let c = Aabb::new(x as f64 + s[0], y as f64 + s[1], z as f64 + s[2], x as f64 + s[3], y as f64 + s[4], z as f64 + s[5]);
            if b.intersects(&c) {
                out.push(c);
            }
        }
        self.block_bounds.insert(PISTON_HEAD, [0.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    }

    // ---- the moving block

    /// `MovingBlock.neighborChanged`: `getBlockEntity` (nothing else).
    pub(super) fn moving_block_neighbor_changed(&mut self, x: i32, y: i32, z: i32) {
        self.lookup_block_entity(x, y, z);
    }

    /// `MovingBlock.onRemoved`: a moving block entity there is finished; else `BlockWithBlockEntity.onRemoved`.
    pub(super) fn moving_block_on_removed(&mut self, x: i32, y: i32, z: i32) {
        match self.lookup_block_entity(x, y, z) {
            Found::Moving(m) => self.moving_finish(&m),
            _ => self.remove_block_entity(x, y, z),
        }
    }

    /// `MovingBlock.dropItems`: the moved block drops its items (chance 1), if there is a moving block entity.
    pub(super) fn moving_block_drop_items(&mut self, x: i32, y: i32, z: i32) {
        if let Found::Moving(m) = self.lookup_block_entity(x, y, z) {
            let (b, meta) = {
                let mb = m.lock().unwrap();
                (mb.moved_block, mb.moved_metadata)
            };
            self.drop_items(x, y, z, b, meta);
        }
    }

    /// `MovingBlock.getCollisionShape(world, x, y, z)`: by the entity's progress; none without one.
    pub(super) fn moving_collision_box(&mut self, x: i32, y: i32, z: i32) -> Option<Aabb> {
        let Found::Moving(m) = self.lookup_block_entity(x, y, z) else { return None };
        let (mut progress, extending, moved, facing) = {
            let mb = m.lock().unwrap();
            (mb.get_progress(0.0), mb.extending, mb.moved_block, mb.facing)
        };
        if extending {
            progress = 1.0f32 - progress;
        }
        self.moving_shape(x, y, z, moved, progress, facing)
    }

    /// `MovingBlock.getCollisionShape(world, x, y, z, movedBlock, progress, facing)`: the moved block's shape with the
    /// far side pulled back by the progress (float arithmetic).
    fn moving_shape(&mut self, x: i32, y: i32, z: i32, moved: i32, progress: f32, facing: i32) -> Option<Aabb> {
        if moved == 0 || moved == MOVING_BLOCK {
            return None;
        }
        let mut b = self.collision_shape(moved, x, y, z)?;
        let f = facing as usize;
        let off = |o: i32| (o as f32 * progress) as f64;
        if DX[f] < 0 {
            b.min_x -= off(DX[f]);
        } else {
            b.max_x -= off(DX[f]);
        }
        if DY[f] < 0 {
            b.min_y -= off(DY[f]);
        } else {
            b.max_y -= off(DY[f]);
        }
        if DZ[f] < 0 {
            b.min_z -= off(DZ[f]);
        } else {
            b.max_z -= off(DZ[f]);
        }
        Some(b)
    }

    // ---- the moving block entity

    /// `MovingBlockEntity.moveEntities(progress, amount)`: the entities in the moving block's box are moved along.
    fn moving_move_entities(&mut self, m: &MovingRef, mut progress: f32, amount: f32) {
        let (extending, moved, facing, x, y, z) = {
            let mb = m.lock().unwrap();
            (mb.extending, mb.moved_block, mb.facing, mb.x, mb.y, mb.z)
        };
        if extending {
            progress = 1.0f32 - progress;
        } else {
            progress -= 1.0;
        }
        let Some(shape) = self.moving_shape(x, y, z, moved, progress, facing) else { return };
        let list = self.entities_in_box(None, &shape);
        let f = facing as usize;
        for id in list {
            let mut e = self.entity_map[&id].clone();
            let (dx, dy, dz) = ((amount * DX[f] as f32) as f64, (amount * DY[f] as f32) as f64, (amount * DZ[f] as f32) as f64);
            if let crate::entity::Entity::Hanging(h) = &mut e {
                // DecorationEntity.move: removed (its items dropped) by any movement
                if !h.base.removed && dx * dx + dy * dy + dz * dz > 0.0 {
                    h.base.removed = true;
                    self.hanging_on_attack(h, None);
                }
                self.entity_map.insert(id, e);
                continue;
            }
            // Entity.move(dx, dy, dz): a mob's is the living one (fall check, step and swim sounds from its own Random, the hazards); every
            // other kind runs the same `Entity.move` as its own tick does and then what its tick does with what the move met (`lastX` /
            // `lastZ` are where its last tick began: `prev_x` / `prev_z`). An end portal block it touches changes its dimension at once; there
            // only the rest of this move is run (`piston_moving_entity`).
            self.piston_moving_entity = true;
            match &mut e {
                crate::entity::Entity::PathMob(m) => {
                    self.living_move_by(&mut m.base, &mut m.living, dx, dy, dz);
                    if let Some(to) = m.base.pending_dimension.take() {
                        // Entity.changeDimension(1) from the end portal block it touched: the mob as it was then goes over
                        let mut old = m.clone();
                        if let Some((b, l)) = self.end_portal_snapshot.take() {
                            (old.base, old.living) = (b, l);
                        }
                        old.base.dimension = to;
                        old.base.pending_dimension = None;
                        old.base.move_only_tail = true;
                        self.push_transfer(crate::entity::Entity::PathMob(old), to);
                        m.base.removed = true;
                    }
                }
                crate::entity::Entity::Bat(b) => {
                    self.living_move_by(&mut b.base, &mut b.living, dx, dy, dz);
                    if let Some(to) = b.base.pending_dimension.take() {
                        let mut old = b.clone();
                        if let Some((base, living)) = self.end_portal_snapshot.take() {
                            (old.base, old.living) = (base, living);
                        }
                        old.base.dimension = to;
                        old.base.pending_dimension = None;
                        old.base.move_only_tail = true;
                        self.push_transfer(crate::entity::Entity::Bat(old), to);
                        b.base.removed = true;
                    }
                }
                crate::entity::Entity::Item(it) => {
                    let (lx, lz) = (it.base.prev_x, it.base.prev_z);
                    let (damage, fizz) = self.move_entity_ex(&mut it.base, dx, dy, dz, false, true);
                    self.item_move_after(it, damage, fizz, lx, lz);
                }
                crate::entity::Entity::XpOrb(o) => {
                    let (lx, lz) = (o.base.prev_x, o.base.prev_z);
                    let (damage, fizz) = self.move_entity_ex(&mut o.base, dx, dy, dz, false, true);
                    self.orb_move_after(o, damage, fizz, lx, lz);
                }
                crate::entity::Entity::Boat(b) => {
                    b.base.in_water = b.in_water;
                    let (ops, fizz) = self.move_boat(b, dx, dy, dz);
                    self.boat_move_after(b, ops, fizz);
                }
                crate::entity::Entity::Minecart(m) => {
                    let (ops, fizz) = self.move_minecart(m, dx, dy, dz);
                    self.minecart_move_after(m, ops, fizz);
                }
                crate::entity::Entity::Player(p) => {
                    // Entity.move of the player (`player_move`: the walk steps, the cactus and fire it meets - taken in order - and the
                    // fire timer with its armour's fire protection)
                    self.player_move(p, dx, dy, dz);
                }
                crate::entity::Entity::PrimedTnt(t) => {
                    let (lx, lz) = (t.base.prev_x, t.base.prev_z);
                    let (ops, fizz) = self.move_entity_ex(&mut t.base, dx, dy, dz, false, true);
                    self.tnt_move_after(t, ops, fizz, lx, lz);
                }
                crate::entity::Entity::FallingBlock(f) => {
                    let (lx, lz) = (f.last_x, f.last_z);
                    let (damage, fizz) = self.move_falling_block(f, dx, dy, dz);
                    self.falling_move_after(f, damage, fizz, lx, lz);
                }
                crate::entity::Entity::Firework(f) => {
                    let (lx, lz) = (f.base.prev_x, f.base.prev_z);
                    f.base.in_water = f.in_water;
                    let (damage, fizz) = self.move_entity_ex(&mut f.base, dx, dy, dz, false, true);
                    self.firework_move_ops(f, damage, fizz, lx, lz);
                }
                crate::entity::Entity::Arrow(a) => {
                    // (`makesSteps()` is false)
                    let (lx, lz) = (a.base.prev_x, a.base.prev_z);
                    a.base.in_water = a.in_water;
                    let (ops, fizz) = self.move_entity_ex(&mut a.base, dx, dy, dz, false, true);
                    piston_plain_after!(self, Arrow, a, ops, fizz, true, lx, lz);
                }
                crate::entity::Entity::Thrown(t) => {
                    let (lx, lz) = (t.base.prev_x, t.base.prev_z);
                    t.base.in_water = t.in_water;
                    let (ops, fizz) = self.move_entity_with_steps(&mut t.base, t.in_water, &mut t.random, dx, dy, dz);
                    piston_plain_after!(self, Thrown, t, ops, fizz, true, lx, lz);
                }
                crate::entity::Entity::EnderEye(t) => {
                    let (lx, lz) = (t.base.prev_x, t.base.prev_z);
                    t.base.in_water = t.in_water;
                    let (ops, fizz) = self.move_entity_with_steps(&mut t.base, t.in_water, &mut t.random, dx, dy, dz);
                    piston_plain_after!(self, EnderEye, t, ops, fizz, true, lx, lz);
                }
                crate::entity::Entity::Fireball(t) => {
                    let (lx, lz) = (t.base.prev_x, t.base.prev_z);
                    t.base.in_water = t.in_water;
                    let (ops, fizz) = self.move_entity_with_steps(&mut t.base, t.in_water, &mut t.random, dx, dy, dz);
                    // (`SmallFireballEntity.takeDamage` and `WitherSkullEntity.takeDamage` are false and nothing else; `ProjectileEntity`'s marks it damaged)
                    let hurts = !(t.small || t.wither);
                    piston_plain_after!(self, Fireball, t, ops, fizz, hurts, lx, lz);
                }
                crate::entity::Entity::Bobber(t) => {
                    let (lx, lz) = (t.base.prev_x, t.base.prev_z);
                    // (it queues the transfer itself when it touches an end portal block)
                    self.bobber_move(t, dx, dy, dz, lx, lz);
                }
                crate::entity::Entity::Crystal(c) => {
                    let (lx, lz) = (c.base.prev_x, c.base.prev_z);
                    let (ops, fizz) = self.move_entity_ex(&mut c.base, dx, dy, dz, false, true);
                    assert!(!fizz, "a burning ender crystal put out while a piston moves it is not ported (its Random is not kept)");
                    let mut hurt = false;
                    let mut crossed = false;
                    for op in ops {
                        match op {
                            crate::entity::HazardOp::Portal => c.base.on_portal_block_collision(lx, lz),
                            crate::entity::HazardOp::EndPortal => {
                                // EndPortalBlock.onEntityCollision -> Entity.changeDimension(1): the crystal is carried over, the rest of the move runs there
                                crossed = true;
                                break;
                            }
                            _ => hurt = true,
                        }
                    }
                    if crossed {
                        self.queue_end_portal_change(crate::entity::Entity::Crystal(c.clone()));
                        c.base.removed = true;
                    } else if hurt {
                        // EnderCrystalEntity.takeDamage (cactus, fire): any damage makes it explode; the moved crystal is where the blast finds it
                        self.entity_map.insert(id, crate::entity::Entity::Crystal(c.clone()));
                        self.crystal_take_damage(id);
                        if let Some(crate::entity::Entity::Crystal(done)) = self.entity_map.get(&id) {
                            *c = done.clone();
                        }
                    }
                }
                crate::entity::Entity::Hanging(_) => unreachable!("handled above"),
            }
            self.piston_moving_entity = false;
            self.entity_map.insert(id, e);
        }
    }

    /// `MovingBlockEntity.finish`: done at once - the block entity is removed and the block put in place.
    pub(super) fn moving_finish(&mut self, m: &MovingRef) {
        let (go, x, y, z, moved, meta) = {
            let mb = m.lock().unwrap();
            (mb.last_progress < 1.0 && mb.has_world, mb.x, mb.y, mb.z, mb.moved_block, mb.moved_metadata)
        };
        if go {
            {
                let mut mb = m.lock().unwrap();
                mb.progress = 1.0;
                mb.last_progress = 1.0;
            }
            self.remove_block_entity(x, y, z);
            m.lock().unwrap().removed = true;
            if self.get_block(x, y, z) == MOVING_BLOCK {
                self.set_block_with_metadata(x, y, z, moved, meta, 3);
                self.neighbor_changed(x, y, z, moved);
                if moved == crate::bp_ext::blocks::OBSERVER {
                    self.observer_landed(x, y, z, meta);
                }
            }
        }
    }

    /// `MovingBlockEntity.tick`: progress by half a block per tick; done a tick after reaching 1.
    fn moving_tick(&mut self, m: &MovingRef) {
        let (last, x, y, z, moved, meta) = {
            let mut mb = m.lock().unwrap();
            mb.last_progress = mb.progress;
            (mb.last_progress, mb.x, mb.y, mb.z, mb.moved_block, mb.moved_metadata)
        };
        if last >= 1.0 {
            self.moving_move_entities(m, 1.0, 0.25);
            self.remove_block_entity(x, y, z);
            m.lock().unwrap().removed = true;
            if self.get_block(x, y, z) == MOVING_BLOCK {
                self.set_block_with_metadata(x, y, z, moved, meta, 3);
                self.neighbor_changed(x, y, z, moved);
                if moved == crate::bp_ext::blocks::OBSERVER {
                    self.observer_landed(x, y, z, meta);
                }
            }
        } else {
            let (progress, extending) = {
                let mut mb = m.lock().unwrap();
                mb.progress += 0.5;
                if mb.progress >= 1.0 {
                    mb.progress = 1.0;
                }
                (mb.progress, mb.extending)
            };
            if extending {
                self.moving_move_entities(m, progress, progress - last + 0.0625f32);
            }
        }
    }

    // ---- block entities in the world

    /// `WorldChunk.getBlockEntityAt` for the chunk's map (creating the block entity of a block that has one and none
    /// stored; a moving block has none to create): a removed moving entity is dropped from the map.
    fn chunk_block_entity(&mut self, x: i32, y: i32, z: i32) -> Found {
        let key = BlockPos { x: x & 15, y, z: z & 15 };
        if self.chunk_at(x >> 4, z >> 4).block_entities.get(&key).is_none() {
            let id = self.get_block(x, y, z);
            if id <= 0 || !block::by_id(id).is_some_and(|b| b.has_block_entity) {
                return Found::None;
            }
            if id != MOVING_BLOCK {
                match BlockEntity::create(id) {
                    Some(be) => self.set_block_entity(x, y, z, be),
                    // a block of ours that says it has a block entity but none is registered: none (not a crash)
                    None if block::is_extension_block(id) => return Found::None,
                    None => panic!("block entity of block {id} not ported yet"),
                }
            }
        }
        match self.chunk_at(x >> 4, z >> 4).block_entities.get(&key) {
            None => Found::None,
            Some(BlockEntity::Piston(m)) => {
                if m.lock().unwrap().removed {
                    self.chunk_at(x >> 4, z >> 4).block_entities.remove(&key);
                    Found::None
                } else {
                    Found::Moving(m.clone())
                }
            }
            Some(_) => Found::Other,
        }
    }

    /// `World.getBlockEntity(x, y, z)`: the pending list while block entities tick, then the chunk, then the pending
    /// list again.
    pub(super) fn lookup_block_entity(&mut self, x: i32, y: i32, z: i32) -> Found {
        if !self.y_in_world(y) {
            return Found::None;
        }
        if self.ticking_block_entities {
            if let Some(m) = self.moving_pending.iter().find(|m| at(m, x, y, z)) {
                return Found::Moving(m.clone());
            }
        }
        let found = self.chunk_block_entity(x, y, z);
        if !matches!(found, Found::None) {
            return found;
        }
        match self.moving_pending.iter().find(|m| at(m, x, y, z)) {
            Some(m) => Found::Moving(m.clone()),
            None => Found::None,
        }
    }

    /// `WorldChunk.setBlockEntityAt` for a moving block entity: it gets the world and position; if the block there
    /// has a block entity it replaces (and marks removed) the stored one.
    fn chunk_set_moving(&mut self, x: i32, y: i32, z: i32, m: &MovingRef) {
        {
            let mut mb = m.lock().unwrap();
            mb.has_world = true;
            mb.x = x;
            mb.y = y;
            mb.z = z;
        }
        let id = self.get_block(x, y, z);
        if id != 0 && block::by_id(id).is_some_and(|b| b.has_block_entity) {
            let key = BlockPos { x: x & 15, y, z: z & 15 };
            if let Some(BlockEntity::Piston(old)) = self.chunk_at(x >> 4, z >> 4).block_entities.get(&key) {
                old.lock().unwrap().removed = true;
            }
            m.lock().unwrap().removed = false;
            let chunk = self.chunk_at(x >> 4, z >> 4);
            chunk.block_entities.insert(key, BlockEntity::Piston(m.clone()));
            chunk.forget_kept_block_entity(x, y, z);
        }
    }

    /// `World.setBlockEntity(x, y, z, blockEntity)` for a moving block entity: while block entities tick it waits in
    /// the pending list (replacing one there for the position); else it joins the list and the chunk at once.
    pub(super) fn set_moving_block_entity(&mut self, x: i32, y: i32, z: i32, m: MovingRef) {
        if m.lock().unwrap().removed {
            return;
        }
        if self.ticking_block_entities {
            {
                let mut mb = m.lock().unwrap();
                mb.x = x;
                mb.y = y;
                mb.z = z;
            }
            self.moving_pending.retain(|p| {
                let hit = {
                    let b = p.lock().unwrap();
                    b.x == x && b.y == y && b.z == z
                };
                if hit {
                    p.lock().unwrap().removed = true;
                }
                !hit
            });
            self.moving_pending.push(m);
        } else {
            self.moving_list_push(m.clone());
            self.chunk_set_moving(x, y, z, &m);
        }
    }

    /// `World.removeBlockEntity(x, y, z)`: while block entities tick the one found is only marked removed (and taken
    /// off the pending list); else it leaves the lists and the chunk's map.
    pub(super) fn remove_block_entity(&mut self, x: i32, y: i32, z: i32) {
        let found = self.lookup_block_entity(x, y, z);
        let ticking = self.ticking_block_entities;
        match found {
            Found::Moving(m) => {
                if ticking {
                    m.lock().unwrap().removed = true;
                    self.pending_remove(&m);
                    return;
                }
                self.pending_remove(&m);
                self.moving_list_remove(&m);
            }
            // (while the block entities tick vanilla only marks the one found removed - `getBlockEntityAt` drops a removed one from the
            // chunk's map the next time it is asked for, the loop drops it from the list - and takes a pending one off the list: no lookup
            // can tell it from one removed at once)
            Found::Other => {}
            Found::None => {}
        }
        self.chunk_remove_block_entity(x, y, z);
    }

    fn pending_remove(&mut self, m: &MovingRef) {
        if let Some(i) = self.moving_pending.iter().position(|p| Arc::ptr_eq(p, m)) {
            self.moving_pending.remove(i);
        }
    }

    /// `WorldChunk.removeBlockEntityAt`: the stored entity leaves the map and is marked removed.
    pub(super) fn chunk_remove_block_entity(&mut self, x: i32, y: i32, z: i32) {
        self.be_list_remove(x, y, z);
        let key = BlockPos { x: x & 15, y, z: z & 15 };
        let chunk = self.chunk_at(x >> 4, z >> 4);
        match chunk.block_entities.remove(&key) {
            Some(BlockEntity::Piston(m)) => m.lock().unwrap().removed = true,
            Some(BlockEntity::Furnace(f)) => {
                self.gone_furnaces.retain(|g| g.0 != (x, y, z));
                if self.gone_furnaces.len() >= 16 {
                    self.gone_furnaces.remove(0);
                }
                self.gone_furnaces.push(((x, y, z), (f.cook_time, f.fuel_time, f.total_fuel_time)));
            }
            Some(BlockEntity::BrewingStand(b)) => {
                self.gone_stands.retain(|g| g.0 != (x, y, z));
                if self.gone_stands.len() >= 16 {
                    self.gone_stands.remove(0);
                }
                self.gone_stands.push(((x, y, z), b.timer));
            }
            _ => {}
        }
        let chunk = self.chunk_at(x >> 4, z >> 4);
        // a kept block entity (an id the port does not read) leaves with the block entity at its position
        chunk.forget_kept_block_entity(x, y, z);
    }

    /// A moving block entity joins `World.blockEntities` (the end of the list). On a server the list is one: its entry in `be_list` is a
    /// marker (see [`World::moving_mark`]), so it ticks where it stands among the others ([`World::tick_be_list`]).
    pub(super) fn moving_list_push(&mut self, m: MovingRef) {
        if !self.is_multiplayer {
            self.be_list.push(Self::moving_mark(&m));
        }
        self.moving_list.push(m);
    }

    /// A moving block entity leaves `World.blockEntities`.
    pub(super) fn moving_list_remove(&mut self, m: &MovingRef) {
        if let Some(i) = self.moving_list.iter().position(|p| Arc::ptr_eq(p, m)) {
            self.moving_list.remove(i);
            if !self.is_multiplayer {
                let mark = Self::moving_mark(m);
                self.be_list.retain(|&p| p != mark);
            }
        }
    }

    /// What a moving block entity is in `be_list`: a position no block has (x = `i32::MIN`) and the object's address.
    pub(super) fn moving_mark(m: &MovingRef) -> (i32, i32, i32) {
        let addr = Arc::as_ptr(m) as usize as u64;
        (i32::MIN, (addr >> 32) as i32, addr as i32)
    }

    /// One moving block entity's turn in the block-entity loop of `World.tickEntities`: it ticks when it is not removed, has its world and
    /// its chunk is loaded; a removed one leaves the list and the chunk's map.
    pub(super) fn tick_moving_entry(&mut self, m: &MovingRef) {
        if !self.moving_list.iter().any(|p| Arc::ptr_eq(p, m)) {
            return;
        }
        let was = std::mem::replace(&mut self.ticking_block_entities, true);
        let (removed, has_world, x, y, z) = {
            let b = m.lock().unwrap();
            (b.removed, b.has_world, b.x, b.y, b.z)
        };
        if !removed && has_world && self.bounds.contains_y(y) && self.is_chunk_loaded_at(x >> 4, z >> 4) {
            self.moving_tick(m);
        }
        let (removed, x, y, z) = {
            let b = m.lock().unwrap();
            (b.removed, b.x, b.y, b.z)
        };
        if removed {
            self.moving_list_remove(m);
            if self.is_chunk_loaded_at(x >> 4, z >> 4) {
                self.chunk_remove_block_entity(x, y, z);
            }
        }
        self.ticking_block_entities = was;
    }

    /// The block-entity phase of `World.tickEntities` after the list: on a client (`moving_inline` false) the moving blocks tick here, in
    /// their own list; on a server they ticked in `be_list`'s order ([`World::tick_be_list`]). Then the pending list joins.
    pub(super) fn tick_block_entities(&mut self, moving_inline: bool) {
        if !moving_inline {
            self.ticking_block_entities = true;
            let mut i = 0;
            while i < self.moving_list.len() {
                let m = self.moving_list[i].clone();
                let (removed, has_world, x, y, z) = {
                    let b = m.lock().unwrap();
                    (b.removed, b.has_world, b.x, b.y, b.z)
                };
                if !removed && has_world && self.bounds.contains_y(y) && self.is_chunk_loaded_at(x >> 4, z >> 4) {
                    self.moving_tick(&m);
                }
                let (removed, x, y, z) = {
                    let b = m.lock().unwrap();
                    (b.removed, b.x, b.y, b.z)
                };
                if removed {
                    self.moving_list_remove(&m);
                    if self.is_chunk_loaded_at(x >> 4, z >> 4) {
                        self.chunk_remove_block_entity(x, y, z);
                    }
                } else {
                    i += 1;
                }
            }
            self.ticking_block_entities = false;
        }
        // `pendingBlockEntities`: each one that was not removed since joins the list (its chunk's map) and `notifyBlockChanged` is called for
        // it, in the order they were put there (moving ones after, in this port's two lists)
        for (x, y, z) in std::mem::take(&mut self.be_pending_notify) {
            if self.is_chunk_loaded_at(x >> 4, z >> 4) && self.chunk_at(x >> 4, z >> 4).block_entities.contains_key(&crate::chunk::BlockPos { x: x & 15, y, z: z & 15 }) {
                self.notify_block_changed(x, y, z);
            }
        }
        let pending = std::mem::take(&mut self.moving_pending);
        for m in pending {
            let (removed, x, y, z) = {
                let b = m.lock().unwrap();
                (b.removed, b.x, b.y, b.z)
            };
            if !removed {
                if !self.moving_list.iter().any(|p| Arc::ptr_eq(p, &m)) {
                    self.moving_list_push(m.clone());
                }
                if self.is_chunk_loaded_at(x >> 4, z >> 4) {
                    self.chunk_set_moving(x, y, z, &m);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{BobberEntity, CrystalEntity, EnderEyeEntity, Entity, FireballEntity, ThrownEntity, ThrownKind};

    /// An empty world; a stone moving block at (0, 64, 0) heading east, half way (`moveEntities(0.5, 0.5625)`), pushing what stands in its cell
    /// into the cell east of it, which holds `block`.
    fn push(block: i32, add: impl FnOnce(&mut World) -> u64) -> (World, u64) {
        let mut w = World::new(false);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        w.set_block_with_metadata(1, 64, 0, block, 0, 0);
        let id = add(&mut w);
        let m = MovingBlockEntity::create(1, 0, 5, true, false);
        {
            let mut mb = m.lock().unwrap();
            (mb.x, mb.y, mb.z) = (0, 64, 0);
        }
        w.moving_move_entities(&m, 0.5, 0.5625);
        (w, id)
    }

    /// `World.tickEntities` has one block-entity list: a moving block entity ticks where it was added among the others (parity-read-tick-order
    /// row 3), and leaves the list when it has finished.
    #[test]
    fn moving_block_ticks_where_it_is_listed() {
        let mut w = World::new(false);
        for cx in -1..=1 {
            for cz in -1..=1 {
                w.insert_chunk(crate::chunk::Chunk::empty(cx, cz));
            }
        }
        w.be_list_add(5, 64, 5);
        w.set_block_with_metadata(0, 64, 0, MOVING_BLOCK, 0, 0);
        let m = MovingBlockEntity::create(1, 0, 5, true, false);
        w.set_moving_block_entity(0, 64, 0, m.clone());
        w.be_list_add(6, 64, 6);
        assert_eq!(w.be_list, vec![(5, 64, 5), World::moving_mark(&m), (6, 64, 6)], "listed in insertion order, the moving block between");
        // (progress 0.5, 1.0, then it removes itself and puts its block down)
        for _ in 0..3 {
            w.tick_be_list();
        }
        assert!(w.moving_list.is_empty());
        assert_eq!(w.be_list, vec![(5, 64, 5), (6, 64, 6)], "a finished moving block leaves the list");
        assert_eq!(w.get_block(0, 64, 0), 1);
    }

    fn added(w: &mut World, e: Entity) -> u64 {
        assert!(w.add_entity(e));
        *w.entity_order.last().expect("the entity just added")
    }

    fn thrown(w: &mut World) -> u64 {
        let mut t = ThrownEntity::new(ThrownKind::Snowball, 0.5, 64.0, 0.5, 5);
        (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z) = (0.0, 0.0, 0.0);
        added(w, Entity::Thrown(t))
    }

    /// A thrown item pushed into a cactus is `Entity.takeDamage` (marked damaged), into a nether portal block it is in a portal; it moved on.
    #[test]
    fn a_pushed_snowball_meets_a_cactus_and_a_nether_portal() {
        let (w, id) = push(81, thrown);
        let e = &w.entity_map[&id];
        assert!(e.base().damaged && e.base().x > 0.9, "x {}", e.base().x);
        let (w, id) = push(90, thrown);
        assert!(w.entity_map[&id].base().in_portal);
    }

    /// An end portal block changes the dimension at once and only the rest of that move runs in the destination.
    #[test]
    fn a_pushed_snowball_in_an_end_portal_block_is_queued_for_the_end() {
        let (w, id) = push(119, thrown);
        assert!(w.entity_map[&id].base().removed);
        assert_eq!(w.pending_transfers.len(), 1);
        let (e, to) = &w.pending_transfers[0];
        assert!(matches!(e, Entity::Thrown(_)) && !e.base().removed && e.base().move_only_tail);
        assert_eq!((*to, e.base().dimension), (1, 1));
        assert!(!w.piston_moving_entity);
    }

    /// A pushed arrow (makes no steps) is marked damaged by a cactus and in a portal by a nether portal block.
    #[test]
    fn a_pushed_arrow_meets_a_cactus_and_a_nether_portal() {
        let arrow = |w: &mut World| {
            let mut a = crate::entity::ArrowEntity::new(0.5, 64.0, 0.5, 3);
            (a.base.velocity_x, a.base.velocity_y, a.base.velocity_z) = (0.0, 0.0, 0.0);
            added(w, Entity::Arrow(a))
        };
        let (w, id) = push(81, arrow);
        assert!(w.entity_map[&id].base().damaged);
        let (w, id) = push(90, arrow);
        assert!(w.entity_map[&id].base().in_portal);
    }

    /// A pushed eye of ender and a bobber are marked in a nether portal block; a large fireball is damaged by a cactus, a small one and a wither
    /// skull take nothing (`SmallFireballEntity.takeDamage` is false and no more).
    #[test]
    fn a_pushed_eye_bobber_and_fireballs() {
        let (w, id) = push(90, |w| {
            let mut t = EnderEyeEntity::new(0.5, 64.0, 0.5, 6);
            t.base.set_position(0.5, 64.0, 0.5);
            added(w, Entity::EnderEye(t))
        });
        assert!(w.entity_map[&id].base().in_portal);
        let (w, id) = push(90, |w| {
            let mut t = BobberEntity::new(0, 0, 7);
            t.base.set_position(0.5, 64.0, 0.5);
            (t.base.velocity_x, t.base.velocity_y, t.base.velocity_z) = (0.0, 0.0, 0.0);
            added(w, Entity::Bobber(t))
        });
        assert!(w.entity_map[&id].base().in_portal);
        for (small, wither, damaged) in [(false, false, true), (true, false, false), (false, true, false)] {
            let (w, id) = push(81, |w| {
                let mut f = FireballEntity::new(small, 8);
                f.wither = wither;
                f.base.set_size(0.3125, 0.3125);
                f.base.set_position(0.5, 64.0, 0.5);
                added(w, Entity::Fireball(f))
            });
            assert_eq!(w.entity_map[&id].base().damaged, damaged, "small {small}, wither {wither}");
        }
    }

    /// An ender crystal pushed into a cactus is damaged: it explodes and is gone.
    #[test]
    fn a_pushed_crystal_in_a_cactus_explodes() {
        let (w, id) = push(81, |w| {
            let mut c = CrystalEntity::new(9);
            c.place(-0.5, 64.0, 0.5, 0.0);
            added(w, Entity::Crystal(c))
        });
        assert!(w.entity_map[&id].base().removed);
    }

    /// An ender crystal pushed into an end portal block changes the dimension (it used to panic): queued for the End like any other entity.
    #[test]
    fn a_pushed_crystal_in_an_end_portal_block_is_queued_for_the_end() {
        let (w, id) = push(119, |w| {
            let mut c = CrystalEntity::new(9);
            c.place(-0.5, 64.0, 0.5, 0.0);
            added(w, Entity::Crystal(c))
        });
        assert!(w.entity_map[&id].base().removed);
        assert_eq!(w.pending_transfers.len(), 1);
        let (e, to) = &w.pending_transfers[0];
        assert!(matches!(e, Entity::Crystal(_)) && !e.base().removed && e.base().move_only_tail);
        assert_eq!((*to, e.base().dimension), (1, 1));
    }
}
