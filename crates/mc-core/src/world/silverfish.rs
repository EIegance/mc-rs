//! Silverfish and infested blocks (D172): `SilverfishEntity` (its old AI additions: the call for help that breaks the infested
//! blocks around it, hiding in stone, cobblestone and stone bricks) and `InfestedBlock.onBroken`, with
//! `MobEntity.animateSpawn`, bug-for-bug.

use super::*;
use crate::entity::{Entity, EntityBase, LivingBase, MobBase, MobKind, PathMob};
use crate::math_helper::floor_d;

/// `Directions.X_OFFSET` / `Y_OFFSET` / `Z_OFFSET`.
const X_OFFSET: [i32; 6] = [0, 0, 0, 0, -1, 1];
const Y_OFFSET: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const Z_OFFSET: [i32; 6] = [0, 0, -1, 1, 0, 0];

/// `InfestedBlock.canBeInfested(block)`: stone, cobblestone, stone bricks.
pub(super) fn can_be_infested(id: i32) -> bool {
    id == 1 || id == 4 || id == 98
}

/// `InfestedBlock.getVariant(block)`.
fn infested_variant(id: i32) -> i32 {
    match id {
        4 => 1,
        98 => 2,
        _ => 0,
    }
}

impl World {
    /// `MobEntity.animateSpawn()`: 20 particles; the server ignores them, but their arguments draw from the mob's Random (three
    /// Gaussians, then three floats).
    pub(super) fn mob_animate_spawn(l: &LivingBase) {
        let r = &l.random;
        for _ in 0..20 {
            r.next_gaussian();
            r.next_gaussian();
            r.next_gaussian();
            r.next_float();
            r.next_float();
            r.next_float();
        }
    }

    /// `new SilverfishEntity(world)` placed at the centre of a block (`setPositionAndAngles(x + 0.5, y, z + 0.5, 0, 0)`), added,
    /// `animateSpawn()` (`InfestedBlock.onBroken`).
    pub(super) fn infested_on_broken(&mut self, x: i32, y: i32, z: i32) {
        let mut s = self.new_animal(MobKind::Silverfish, 0.0, 0.0, 0.0);
        Self::set_position_and_angles(&mut s.base, &mut s.living, x as f64 + 0.5, y as f64, z as f64 + 0.5, 0.0, 0.0);
        let id = self.add_entity_id(Entity::PathMob(Box::new(s)));
        if let Some(id) = id {
            if let Some(Entity::PathMob(s)) = self.entity_map.get(&id) {
                Self::mob_animate_spawn(&s.living);
            }
        }
        // (`addEntity` answers false for a chunk that is not loaded: the unadded mob animates its spawn on its own Random and is gone)
    }

    /// `SilverfishEntity.takeDamage` before `super.takeDamage`: a blow from an entity or magic starts the call for help (20 ticks).
    pub(super) fn silverfish_hurt(m: &mut PathMob) {
        if m.kind == MobKind::Silverfish && m.silverfish_delay <= 0 {
            m.silverfish_delay = 20;
        }
    }

    /// [`World::silverfish_hurt`] on the call-for-help delay of a silverfish.
    pub(super) fn silverfish_hurt_delay(delay: &mut i32) {
        if *delay <= 0 {
            *delay = 20;
        }
    }

    /// `SilverfishEntity.aiTick()` after `super.aiTick()` (the old AI): the call for help counts down and, at 0, breaks infested
    /// blocks around (each makes a new silverfish; a coin flip ends the search); a silverfish with no walk target and no path
    /// hides in a stone block next to it (one of six faces) or wanders.
    pub(super) fn silverfish_ai_tick_post(&mut self, e: &mut EntityBase, l: &mut LivingBase, m: &mut MobBase, delay: &mut i32, path: &mut Option<super::ai::Path>) {
        if *delay > 0 {
            *delay -= 1;
            if *delay == 0 {
                let (x, y, z) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
                let mut found = false;
                let step = |v: i32| if v <= 0 { 1 - v } else { 0 - v };
                let mut dy = 0;
                while !found && (-5..=5).contains(&dy) {
                    let mut dx = 0;
                    while !found && (-10..=10).contains(&dx) {
                        let mut dz = 0;
                        while !found && (-10..=10).contains(&dz) {
                            let (bx, by, bz) = (x + dx, y + dy, z + dz);
                            if self.get_block(bx, by, bz) == 97 {
                                if !self.mob_griefing {
                                    let meta = self.get_block_metadata(bx, by, bz);
                                    let to = match meta {
                                        1 => 4,
                                        2 => 98,
                                        _ => 1,
                                    };
                                    self.set_block_with_metadata(bx, by, bz, to, 0, 3);
                                } else {
                                    // World.breakBlock(x, y, z, false): the break event, then the removal
                                    let meta = self.get_block_metadata(bx, by, bz);
                                    self.do_event(None, 2001, bx, by, bz, 97 + (meta << 12));
                                    self.set_block_with_metadata(bx, by, bz, 0, 0, 3);
                                }
                                self.infested_on_broken(bx, by, bz);
                                if l.random.next_boolean() {
                                    found = true;
                                }
                            }
                            dz = step(dz);
                        }
                        dx = step(dx);
                    }
                    dy = step(dy);
                }
            }
        }
        if m.walk_target.is_none() && path.is_none() {
            let (x, y, z) = (floor_d(e.x), floor_d(e.y + 0.5), floor_d(e.z));
            let face = l.random.next_int_bounded(6) as usize;
            let (fx, fy, fz) = (x + X_OFFSET[face], y + Y_OFFSET[face], z + Z_OFFSET[face]);
            let block = self.get_block(fx, fy, fz);
            if can_be_infested(block) {
                self.set_block_with_metadata(fx, fy, fz, 97, infested_variant(block), 3);
                Self::mob_animate_spawn(l);
                e.removed = true;
            } else {
                self.old_ai_update_wandering_path_pub(e, l, MobKind::Silverfish, path);
            }
        } else if m.walk_target.is_some() && path.is_none() {
            m.walk_target = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `addEntity` answers false for a chunk that is not loaded: a silverfish made there is dropped (it used to panic).
    #[test]
    fn a_silverfish_in_an_unloaded_chunk_is_dropped() {
        let mut w = World::new(true);
        w.infested_on_broken(1000, 64, 1000);
        assert_eq!(w.entities().count(), 0);
    }
}
