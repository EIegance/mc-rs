//! Zombie reinforcements and leader zombies (D172): the end of `ZombieEntity.takeDamage` (a hurt zombie with a target calls
//! a new zombie on a roll of its `zombie.spawnReinforcements` attribute) and the "Leader zombie bonus" modifiers of
//! `ZombieEntity.initialize`, bug-for-bug.

use super::mobs::Attacker;
use super::*;
use crate::entity::{AttrMod, Entity, LivingBase, MobKind, PathMob};
use crate::math_helper::floor_d;

/// What a monster that is being ticked owns besides its entity and living bases (the world's tick works on clones split
/// into parts): its target fields, and for the kinds whose `takeDamage` reads them the enderman's, the pigman's and the
/// silverfish's own state (`None` where the caller's AI never runs such a kind).
pub(super) struct MonsterParts<'a> {
    pub mob: &'a mut crate::entity::MobBase,
    pub ender: Option<&'a mut crate::entity::EnderState>,
    pub pigman: Option<&'a mut crate::entity::PigmanState>,
    pub silverfish_delay: Option<&'a mut i32>,
}

impl<'a> MonsterParts<'a> {
    /// Only the target fields (the goal AI's kinds: zombie, skeleton, creeper, witch ...).
    pub(super) fn goal(mob: &'a mut crate::entity::MobBase) -> Self {
        MonsterParts { mob, ender: None, pigman: None, silverfish_delay: None }
    }
}

impl World {
    /// The `takeDamage(source, amount)` of a monster kind (`MonsterEntity` and the overrides of the enderman, the pigman, the
    /// silverfish and the zombies), in vanilla's order, on the parts of a monster: the enderman's rage (a player's blow, an
    /// arrow's teleport), the pigman's anger (a player's blow), the silverfish's call, `LivingEntity.takeDamage`, then the
    /// attacker becomes the walk target (unless it is the rider, the vehicle or the monster itself) and a zombie with a
    /// target calls reinforcements. `held_out`: see [`World::zombie_reinforcements`].
    #[allow(clippy::too_many_arguments)]
    pub(super) fn monster_take_damage_parts(&mut self, e: &mut crate::entity::EntityBase, l: &mut LivingBase, p: &mut MonsterParts, kind: MobKind, attacker: Option<Attacker>, amount: f32, bypasses_armor: bool, held_out: Option<crate::entity::Aabb>) -> bool {
        let attacker_id = attacker.map(|a| a.id);
        if kind == MobKind::Enderman {
            // EndermanEntity.takeDamage: setAngry(true); an EntityDamageSource with a player attacker: attackedByPlayer
            let ender = p.ender.as_deref_mut().expect("an enderman's state");
            l.set_ender_angry(true);
            if attacker.is_some_and(|a| a.player) {
                ender.attacked_by_player = true;
            }
            // `source instanceof ProjectileDamageSource`: attackedByPlayer is cleared and the enderman teleports (up to 64 tries),
            // taking no damage; true when one succeeded
            if l.damage_flags.projectile {
                l.damage_flags = Default::default();
                ender.attacked_by_player = false;
                for _ in 0..64 {
                    if self.enderman_teleport(e, l) {
                        return true;
                    }
                }
                return false;
            }
        }
        if kind == MobKind::ZombiePigman {
            // ZombiePigmanEntity.takeDamage: a player's blow angers the pigmen around (and this one)
            if let Some(a) = attacker.filter(|a| a.player) {
                let pigman = p.pigman.as_deref_mut().expect("a pigman's state");
                self.pigman_anger_around_parts(e, l, &mut *p.mob, pigman, a.id);
            }
        }
        // SilverfishEntity.takeDamage: an EntityDamageSource (an attacker) or magic
        if kind == MobKind::Silverfish && (attacker.is_some() || bypasses_armor) {
            Self::silverfish_hurt_delay(p.silverfish_delay.as_deref_mut().expect("a silverfish's delay"));
        }
        let hit = Self::living_take_damage_from(self, e, l, amount, bypasses_armor, false, None, attacker);
        if hit {
            // MonsterEntity.takeDamage: its rider and its vehicle (and itself) do not become the walk target
            // (VOX-CLERIC-SUMMON: a spectral minion never turns on whoever hits it, same rule as the player-melee path)
            if !l.minion && e.rider != attacker_id && e.vehicle != attacker_id && attacker_id != Some(e.id) {
                p.mob.walk_target = attacker_id;
            }
            if matches!(kind, MobKind::Zombie | MobKind::ZombiePigman) {
                self.zombie_reinforcements_parts(e, l, &*p.mob, attacker, held_out);
            }
        }
        hit
    }

    /// `world.addEntity(mob)` and then what the caller does to it (`initialize`, a target): the changes are made at once, but
    /// the server's tracker, which vanilla runs inside `addEntity`, sees the mob as it was added (see `add_snapshots`).
    pub(super) fn add_mob_then(&mut self, m: PathMob, f: impl FnOnce(&mut World, &mut PathMob)) -> Option<u64> {
        let id = self.add_entity_id(Entity::PathMob(Box::new(m)))?;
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
        self.zombie_reinforcements_parts(&m.base, &mut m.living, &m.mob, attacker, held_out)
    }

    /// [`World::zombie_reinforcements`] on the parts of the zombie (a zombie that is being ticked hurts itself on a thorns blow).
    pub(super) fn zombie_reinforcements_parts(&mut self, e: &crate::entity::EntityBase, l: &mut LivingBase, mob: &crate::entity::MobBase, attacker: Option<Attacker>, held_out: Option<crate::entity::Aabb>) {
        self.zombie_reinforcements_targets(e, l, (mob.attack_target, mob.walk_target), attacker, held_out)
    }

    /// [`World::zombie_reinforcements`] with the zombie's `(attackTarget, walkTarget)` instead of its mob fields.
    pub(super) fn zombie_reinforcements_targets(&mut self, e: &crate::entity::EntityBase, l: &mut LivingBase, targets: (Option<u64>, Option<u64>), attacker: Option<Attacker>, held_out: Option<crate::entity::Aabb>) {
        // (VOX-CLERIC-SUMMON: a spectral minion calls no real zombie to the village)
        if l.minion {
            return;
        }
        let mut target = targets.0;
        // (`getWalkTarget() instanceof LivingEntity`, `source.getAttacker() instanceof LivingEntity`: the arrow of a dispenser, which
        // is its own attacker and so the walk target of a monster it hit, is neither)
        let nonliving = |w: &World, id: u64| attacker.is_some_and(|a| a.id == id && !a.living) || matches!(w.entity_map.get(&id), Some(e) if !matches!(e, Entity::Player(_) | Entity::PathMob(_) | Entity::Bat(_)));
        if target.is_none() {
            target = targets.1.filter(|&t| !nonliving(self, t));
        }
        if target.is_none() {
            target = attacker.filter(|a| a.living).map(|a| a.id);
        }
        let Some(target) = target else { return };
        if !(self.difficulty >= 3 && (l.random.next_float() as f64) < l.reinforcement_value()) {
            return;
        }
        let (x, y, z) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        let mut z7 = self.new_animal(MobKind::Zombie, 0.0, 0.0, 0.0);
        for _ in 0..50 {
            let r = &l.random;
            let x9 = x + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            let y10 = y + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            let z11 = z + crate::math_helper::next_int(r, 7, 40) * crate::math_helper::next_int(r, -1, 1);
            if self.has_solid_top(x9, y10 - 1, z11) && self.get_raw_brightness(x9, y10, z11) < 10 {
                z7.base.set_position(x9 as f64, y10 as f64, z11 as f64);
                // (the zombie itself is out of the world's map here: it blocks the spot all the same)
                let blocked_by_caller = !e.removed && e.shape.intersects(&z7.base.shape) || held_out.is_some_and(|b| b.intersects(&z7.base.shape));
                if !blocked_by_caller && self.is_unobstructed_pub(&z7.base.shape) && self.get_collisions(&z7.base.shape).is_empty() && !self.contains_liquid_pub(&z7.base.shape) {
                    // (addEntity first, then setAttackTarget and initialize(null))
                    // (`addEntity` answers false for a chunk that is not loaded: the callee is lost, the caller still pays its charge)
                    let _ = self.add_mob_then(z7, |w, callee| {
                        callee.mob.attack_target = Some(target);
                        w.monster_initialize(callee, &mut None);
                        callee.living.reinforce_mods.push(AttrMod { name: mc_jvm::JString::from("Zombie reinforcement callee charge"), amount: -0.05f32 as f64, operation: 0, id: (0, 0) });
                    });
                    l.reinforce_mods.push(AttrMod { name: mc_jvm::JString::from("Zombie reinforcement caller charge"), amount: -0.05f32 as f64, operation: 0, id: (0, 0) });
                    return;
                }
            }
        }
        // the zombie was constructed all the same
        self.entity_constructed_unused();
    }
}
