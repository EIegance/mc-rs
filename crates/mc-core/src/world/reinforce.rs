//! Zombie reinforcements and leader zombies (D172): the end of `ZombieEntity.takeDamage` (a hurt zombie with a target calls
//! a new zombie on a roll of its `zombie.spawnReinforcements` attribute) and the "Leader zombie bonus" modifiers of
//! `ZombieEntity.initialize`, bug-for-bug.

use super::mobs::Attacker;
use super::*;
use crate::entity::{AttrMod, Entity, LivingBase, MobKind, PathMob};
use crate::math_helper::floor_d;

impl World {
    /// `world.addEntity(mob)` and then what the caller does to it (`initialize`, a target): the changes are made at once, but
    /// the server's tracker, which vanilla runs inside `addEntity`, sees the mob as it was added (see `add_snapshots`).
    pub(super) fn add_mob_then(&mut self, m: PathMob, f: impl FnOnce(&mut World, &mut PathMob)) -> Option<u64> {
        let id = self.add_entity_id(Entity::PathMob(m))?;
        if self.entity_events.contains(&EntityEvent::Added(id)) {
            let snapshot = self.entity_map[&id].clone();
            self.add_snapshots.insert(id, snapshot);
        }
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!("the mob was just added") };
        f(self, &mut m);
        self.entity_map.insert(id, Entity::PathMob(m));
        Some(id)
    }

    /// A mob that was constructed and never added (a probe's discarded attempt) still took a network id and an entity Random.
    pub fn mob_constructed_unused(&mut self) {
        self.entity_constructed_unused();
    }

    /// `EntityAttributeInstance.addModifier` on the maximum health: the base is kept, the value recomputed
    /// (`getMaxHealth()` is its `float`), and the tracker is told.
    pub(super) fn add_health_modifier(l: &mut LivingBase, name: &str, amount: f64, operation: i32) {
        if l.health_base.is_none() {
            l.health_base = Some(l.max_health as f64);
        }
        l.health_mods.push(AttrMod { name: mc_jvm::JString::from(name), amount, operation, id: (0, 0) });
        l.max_health = crate::entity::attribute_value(l.health_base.expect("a base"), &l.health_mods) as f32;
        l.max_health_dirty = true;
    }

    /// The part of `ZombieEntity.takeDamage` after `super.takeDamage` returned true: the target is the attack target, else the
    /// walk target when living, else the attacker; on hard difficulty a roll against the reinforcement chance builds a zombie
    /// at a random spot 7 to 40 blocks away (50 tries).
    ///
    /// `held_out` is the box of the attacking player when the network handler has taken him out of the map (he is in the original's
    /// entity list all the same: the new zombie cannot be put where he stands).
    pub(super) fn zombie_reinforcements(&mut self, m: &mut PathMob, attacker: Option<Attacker>, held_out: Option<crate::entity::Aabb>) {
        let mut target = m.mob.attack_target;
        // (`getWalkTarget() instanceof LivingEntity`, `source.getAttacker() instanceof LivingEntity`: the arrow of a dispenser, which
        // is its own attacker and so the walk target of a monster it hit, is neither)
        let nonliving = |w: &World, id: u64| attacker.is_some_and(|a| a.id == id && !a.living) || matches!(w.entity_map.get(&id), Some(e) if !matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)));
        if target.is_none() {
            target = m.mob.walk_target.filter(|&t| !nonliving(self, t));
        }
        if target.is_none() {
            target = attacker.filter(|a| a.living).map(|a| a.id);
        }
        let Some(target) = target else { return };
        if !(self.difficulty >= 3 && (m.living.random.next_float() as f64) < m.living.reinforcement_value()) {
            return;
        }
        let (x, y, z) = (floor_d(m.base.x), floor_d(m.base.y), floor_d(m.base.z));
        let mut z7 = self.new_animal(MobKind::Zombie, 0.0, 0.0, 0.0);
        for _ in 0..50 {
            let r = &m.living.random;
            let x9 = x + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            let y10 = y + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            let z11 = z + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            if self.has_solid_top(x9, y10 - 1, z11) && self.get_raw_brightness(x9, y10, z11) < 10 {
                z7.base.set_position(x9 as f64, y10 as f64, z11 as f64);
                // (the zombie itself is out of the world's map here: it blocks the spot all the same)
                let blocked_by_caller = !m.base.removed && m.base.shape.intersects(&z7.base.shape) || held_out.is_some_and(|b| b.intersects(&z7.base.shape));
                if !blocked_by_caller && self.is_unobstructed_pub(&z7.base.shape) && self.get_collisions(&z7.base.shape).is_empty() && !self.contains_liquid_pub(&z7.base.shape) {
                    // (addEntity first, then setAttackTarget and initialize(null))
                    self.add_mob_then(z7, |w, callee| {
                        callee.mob.attack_target = Some(target);
                        w.monster_initialize(callee, &mut None);
                        callee.living.reinforce_mods.push(AttrMod { name: mc_jvm::JString::from("Zombie reinforcement callee charge"), amount: -0.05f32 as f64, operation: 0, id: (0, 0) });
                    })
                    .expect("a reinforcement added in an unloaded chunk is not ported");
                    m.living.reinforce_mods.push(AttrMod { name: mc_jvm::JString::from("Zombie reinforcement caller charge"), amount: -0.05f32 as f64, operation: 0, id: (0, 0) });
                    return;
                }
            }
        }
        // the zombie was constructed all the same
        self.entity_constructed_unused();
    }
}
