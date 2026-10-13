//! The target selector of a mob (`MobEntity.targetSelector`, D117): `RevengeGoal` and `ActiveTargetGoal` over
//! `TrackTargetGoal`, ticked by the same `GoalSelector.tick` logic as the goal selector (every third tick all goals are
//! re-checked in order, otherwise only the active ones continue), before the goal selector. Also `MobEntity.canSee`
//! and `getSafeFallDistance`.
//!
//! The visibility cache (`MobVisibilityCache`, cleared at the start of each `serverTickAi`) only memoises `canSee` within
//! a tick, in which neither the mob nor its target moves: it is not modelled, every query traces the ray.
//!
//! Not ported (panics): a target goal with `checkCanNavigate` (none exists).

use super::*;
use super::ai::Navigation;
use crate::entity::{Aabb, Entity, EntityBase, LivingBase, MobBase, MobKind, TameState, TargetGoal, TargetKind, TargetSelector};

impl World {
    /// A living entity's position, eye height (a server player's `getEyeHeight()` is 1.62F), box bottom and width.
    pub(super) fn target_body(&self, id: u64) -> Option<(f64, f64, f64, f32, f64, f32)> {
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) => Some((p.base.x, p.base.y, p.base.z, 1.62f32, p.base.shape.min_y, p.base.width)),
            Some(Entity::PathMob(m)) => Some((m.base.x, m.base.y, m.base.z, m.living.eye_height(&m.base), m.base.shape.min_y, m.base.width)),
            Some(Entity::Bat(b)) => Some((b.base.x, b.base.y, b.base.z, b.living.eye_height(&b.base), b.base.shape.min_y, b.base.width)),
            _ => None,
        }
    }

    /// `LivingEntity.canSee(entity)`: no block on the ray from the eyes to the target's eyes.
    pub(super) fn mob_can_see(&mut self, e: &EntityBase, l: &LivingBase, target: u64) -> bool {
        let Some((tx, ty, tz, eye, _, _)) = self.target_body(target) else { return false };
        let from = (e.x, e.y + l.eye_height(e) as f64, e.z);
        let to = (tx, ty + eye as f64, tz);
        self.ray_trace(from, to).is_none()
    }

    /// `MobEntity.getSafeFallDistance()` (used by every path search; a creeper's own: below) 3 without an attack target, else the health above
    /// a third of the maximum, less 4 per difficulty step below normal, at least 0, plus 3.
    pub(super) fn mob_safe_fall(&self, l: &LivingBase, attack_target: Option<u64>) -> i32 {
        if attack_target.is_none() {
            return 3;
        }
        if l.creeper_fuse.is_some() {
            // CreeperEntity.getSafeFallDistance: 3 + (int)(health - 1)
            return 3 + (l.health - 1.0f32) as i32;
        }
        let a = (l.health - l.max_health * 0.33f32) as i32;
        let b = a.wrapping_sub((3 - self.difficulty).wrapping_mul(4));
        b.max(0) + 3
    }

    /// `TrackTargetGoal.canTarget(target, false)` without `checkCanNavigate`.
    fn track_can_target(&mut self, e: &EntityBase, l: &LivingBase, tame: &TameState, target: Option<u64>, check_visibility: bool) -> bool {
        let Some(t) = target else { return false };
        if t == e.id {
            return false;
        }
        if !self.entity_alive(t) {
            return false;
        }
        match self.entity_map.get(&t) {
            // MobEntity.canAttack(class): creepers and ghasts are never attacked
            Some(Entity::PathMob(m)) if m.kind == MobKind::Creeper => return false,
            _ => {}
        }
        if !tame.owner.is_empty() {
            // a tameable mob with an owner: not its owner's other pets, not the owner
            if matches!(self.entity_map.get(&t), Some(Entity::PathMob(m)) if m.kind == MobKind::Wolf && m.tame.owner == tame.owner) {
                return false;
            }
            if self.tame_owner(tame) == Some(t) {
                return false;
            }
        } else if matches!(self.entity_map.get(&t), Some(Entity::Player(p)) if p.abilities.invulnerable) {
            // a player with abilities.invulnerable (creative) is not targeted
            return false;
        }
        // isValidGoalTarget: no village restriction
        if check_visibility && !self.mob_can_see(e, l, t) {
            return false;
        }
        true
    }

    /// `TrackTargetGoal.shouldContinue()`.
    fn track_should_continue(&mut self, e: &EntityBase, l: &LivingBase, m: &MobBase, nav: &Navigation, check_visibility: bool, time_without_visibility: &mut i32) -> bool {
        let Some(t) = m.attack_target else { return false };
        if !self.entity_alive(t) {
            return false;
        }
        let range = nav.follow_range;
        let (tx, ty, tz, ..) = self.target_body(t).expect("an alive target has a body");
        let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
        if dx * dx + dy * dy + dz * dz > range * range {
            return false;
        }
        if check_visibility {
            if self.mob_can_see(e, l, t) {
                *time_without_visibility = 0;
            } else {
                *time_without_visibility += 1;
                if *time_without_visibility > 60 {
                    return false;
                }
            }
        }
        true
    }

    /// `GoalSelector.canUse` for goals that all share control bit 1 and can all be stopped: no active goal of lower or
    /// equal priority (a higher number) blocks it.
    fn target_can_use(ts: &TargetSelector, i: usize) -> bool {
        let p = ts.goals[i].0;
        !ts.goals.iter().enumerate().any(|(j, (pj, _))| j != i && p >= *pj && ts.active.contains(&j))
    }

    fn target_goal_should_continue(&mut self, e: &EntityBase, l: &LivingBase, m: &MobBase, nav: &Navigation, goal: &mut TargetGoal) -> bool {
        match goal {
            TargetGoal::Revenge { time_without_visibility, .. }
            | TargetGoal::AttackWithOwner { time_without_visibility, .. }
            | TargetGoal::OwnerHurt { time_without_visibility, .. } => self.track_should_continue(e, l, m, nav, false, time_without_visibility),
            TargetGoal::ActiveTarget { check_visibility, time_without_visibility, .. } | TargetGoal::UntamedActiveTarget { check_visibility, time_without_visibility, .. } => {
                let cv = *check_visibility;
                self.track_should_continue(e, l, m, nav, cv, time_without_visibility)
            }
        }
    }

    /// `RevengeGoal.canStart` / `ActiveTargetGoal.canStart`.
    fn target_goal_can_start(&mut self, e: &EntityBase, l: &mut LivingBase, nav: &Navigation, tame: &TameState, goal: &mut TargetGoal) -> bool {
        match goal {
            TargetGoal::Revenge { last_attacked_time, .. } => l.last_attacked_time != *last_attacked_time && self.track_can_target(e, l, tame, l.attacker, false),
            TargetGoal::AttackWithOwner { last_time, target, .. } => {
                if !tame.tamed {
                    return false;
                }
                let Some(owner) = self.tame_owner(tame) else { return false };
                let Some(Entity::Player(o)) = self.entity_map.get(&owner) else { return false };
                *target = o.living.attacker;
                let time = o.living.last_attacked_time;
                time != *last_time && self.track_can_target(e, l, tame, *target, false) && self.wolf_should_attack(target.expect("a target"), owner)
            }
            TargetGoal::OwnerHurt { last_time, target, .. } => {
                if !tame.tamed {
                    return false;
                }
                let Some(owner) = self.tame_owner(tame) else { return false };
                let Some(Entity::Player(o)) = self.entity_map.get(&owner) else { return false };
                *target = o.living.last_attacked_mob;
                let time = o.living.last_attack_time;
                time != *last_time && self.track_can_target(e, l, tame, *target, false) && self.wolf_should_attack(target.expect("a target"), owner)
            }
            TargetGoal::UntamedActiveTarget { kind, chance, check_visibility, target, time_without_visibility } => {
                if tame.tamed {
                    return false;
                }
                let mut g = TargetGoal::ActiveTarget { kind: *kind, chance: *chance, check_visibility: *check_visibility, target: *target, time_without_visibility: *time_without_visibility };
                let started = self.target_goal_can_start(e, l, nav, tame, &mut g);
                if let TargetGoal::ActiveTarget { target: t, .. } = g {
                    *target = t;
                }
                started
            }
            TargetGoal::ActiveTarget { kind, chance, check_visibility, target, .. } => {
                if *chance > 0 && l.random.next_int_bounded(*chance) != 0 {
                    return false;
                }
                match kind {
                    TargetKind::Player | TargetKind::Sheep | TargetKind::Villager => {
                        let range = nav.follow_range;
                        let b = e.shape.grown(range, 4.0, range);
                        let mut found: Vec<(u64, f64)> = Vec::new();
                        let cv = *check_visibility;
                        let want_sheep = *kind == TargetKind::Sheep;
                        let want_villager = *kind == TargetKind::Villager;
                        for id in self.entities_in_box(None, &b) {
                            match self.entity_map.get(&id) {
                                Some(Entity::Player(_)) if !want_sheep && !want_villager => {}
                                Some(Entity::PathMob(m)) if want_sheep && m.kind == MobKind::Sheep => {}
                                Some(Entity::PathMob(m)) if want_villager && m.kind == MobKind::Villager => {}
                                _ => continue,
                            }
                            if !self.track_can_target(e, l, tame, Some(id), cv) {
                                continue;
                            }
                            let (tx, ty, tz, ..) = self.target_body(id).expect("a candidate");
                            let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
                            found.push((id, dx * dx + dy * dy + dz * dz));
                        }
                        // Collections.sort with the distance comparator: stable
                        found.sort_by(|a, b| {
                            if a.1 < b.1 {
                                std::cmp::Ordering::Less
                            } else if a.1 > b.1 {
                                std::cmp::Ordering::Greater
                            } else {
                                std::cmp::Ordering::Equal
                            }
                        });
                        match found.first() {
                            Some(&(id, _)) => {
                                *target = Some(id);
                                true
                            }
                            None => false,
                        }
                    }
                }
            }
        }
    }

    /// `RevengeGoal.start` / `ActiveTargetGoal.start`, then `TrackTargetGoal.start`.
    #[allow(clippy::too_many_arguments)]
    fn target_goal_start(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, nav: &Navigation, kind: MobKind, tame: &mut TameState, goal: &mut TargetGoal) {
        let wolf = kind == MobKind::Wolf;
        match goal {
            TargetGoal::AttackWithOwner { last_time, target, time_without_visibility } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                if let Some(Entity::Player(o)) = self.tame_owner(tame).and_then(|o| self.entity_map.get(&o)) {
                    *last_time = o.living.last_attacked_time;
                }
                *time_without_visibility = 0;
            }
            TargetGoal::OwnerHurt { last_time, target, time_without_visibility } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                if let Some(Entity::Player(o)) = self.tame_owner(tame).and_then(|o| self.entity_map.get(&o)) {
                    *last_time = o.living.last_attack_time;
                }
                *time_without_visibility = 0;
            }
            TargetGoal::Revenge { call_others, last_attacked_time, time_without_visibility } => {
                Self::wolf_set_attack_target(m, tame, wolf, l.attacker);
                *last_attacked_time = l.last_attacked_time;
                if *call_others {
                    let range = nav.follow_range;
                    let b = Aabb::new(e.x, e.y, e.z, e.x + 1.0, e.y + 1.0, e.z + 1.0).grown(range, 10.0, range);
                    for id in self.entities_in_box(None, &b) {
                        if id == e.id {
                            continue;
                        }
                        // getEntitiesOfType(mob.getClass(), box): this mob's own class; not on the attacker's team (no teams)
                        if let Some(Entity::PathMob(o)) = self.entity_map.get_mut(&id) {
                            if o.kind == kind && o.mob.attack_target.is_none() {
                                Self::wolf_set_attack_target(&mut o.mob, &mut o.tame, o.kind == MobKind::Wolf, l.attacker);
                            }
                        }
                    }
                }
                *time_without_visibility = 0;
            }
            TargetGoal::ActiveTarget { target, time_without_visibility, .. } | TargetGoal::UntamedActiveTarget { target, time_without_visibility, .. } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                *time_without_visibility = 0;
            }
        }
    }

    /// `MobEntity.targetSelector.tick()`: `GoalSelector.tick` over the target goals (they have no `tick` of their own).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn target_selector_tick(&mut self, e: &EntityBase, l: &mut LivingBase, m: &mut MobBase, nav: &Navigation, kind: MobKind, tame: &mut TameState, ts: &mut TargetSelector) {
        if ts.goals.is_empty() {
            return;
        }
        let mut to_start = Vec::new();
        let t = ts.ticks;
        ts.ticks += 1;
        if t % 3 == 0 {
            for i in 0..ts.goals.len() {
                if let Some(pos) = ts.active.iter().position(|&a| a == i) {
                    if Self::target_can_use(ts, i) && self.target_goal_should_continue(e, l, m, nav, &mut ts.goals[i].1) {
                        continue;
                    }
                    // TrackTargetGoal.stop
                    Self::wolf_set_attack_target(m, tame, kind == MobKind::Wolf, None);
                    ts.active.remove(pos);
                }
                if Self::target_can_use(ts, i) && self.target_goal_can_start(e, l, nav, tame, &mut ts.goals[i].1) {
                    to_start.push(i);
                    ts.active.push(i);
                }
            }
        } else {
            let mut k = 0;
            while k < ts.active.len() {
                let i = ts.active[k];
                if !self.target_goal_should_continue(e, l, m, nav, &mut ts.goals[i].1) {
                    Self::wolf_set_attack_target(m, tame, kind == MobKind::Wolf, None);
                    ts.active.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        for i in to_start {
            self.target_goal_start(e, l, m, nav, kind, tame, &mut ts.goals[i].1);
        }
    }
}
