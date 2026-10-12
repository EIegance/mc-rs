//! The target selector of a mob (`MobEntity.targetSelector`, D117): `RevengeGoal` and `ActiveTargetGoal` over
//! `TrackTargetGoal`, ticked by the same `GoalSelector.tick` logic as the goal selector (every third tick all goals are
//! re-checked in order, otherwise only the active ones continue), before the goal selector. Also `MobEntity.canSee`
//! and `getSafeFallDistance`.
//!
//! The visibility cache (`MobVisibilityCache`, cleared at the start of each `serverTickAi`) only memoises `canSee` within
//! a tick, in which neither the mob nor its target moves: it is not modelled, every query traces the ray.
//!
//! Not ported (panics): a skeleton or creeper acquiring a target (their attack, ignition and arrows), a target
//! goal with `checkCanNavigate` (none exists).

use super::*;
use super::ai::Navigation;
use crate::entity::{Aabb, Entity, EntityBase, LivingBase, MobBase, MobKind, TargetGoal, TargetKind, TargetSelector};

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

    /// `MobEntity.getSafeFallDistance()` (used by every path search): 3 without an attack target, else the health above
    /// a third of the maximum, less 4 per difficulty step below normal, at least 0, plus 3.
    pub(super) fn mob_safe_fall(&self, l: &LivingBase, attack_target: Option<u64>) -> i32 {
        if attack_target.is_none() {
            return 3;
        }
        let a = (l.health - l.max_health * 0.33f32) as i32;
        let b = a.wrapping_sub((3 - self.difficulty).wrapping_mul(4));
        b.max(0) + 3
    }

    /// `TrackTargetGoal.canTarget(target, false)` without `checkCanNavigate`.
    fn track_can_target(&mut self, e: &EntityBase, l: &LivingBase, target: Option<u64>, check_visibility: bool) -> bool {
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
            // a player with abilities.invulnerable (creative) is not targeted; not tameable
            Some(Entity::Player(p)) if p.abilities.invulnerable => return false,
            _ => {}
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
            TargetGoal::Revenge { time_without_visibility, .. } => self.track_should_continue(e, l, m, nav, false, time_without_visibility),
            TargetGoal::ActiveTarget { check_visibility, time_without_visibility, .. } => {
                let cv = *check_visibility;
                self.track_should_continue(e, l, m, nav, cv, time_without_visibility)
            }
        }
    }

    /// `RevengeGoal.canStart` / `ActiveTargetGoal.canStart`.
    fn target_goal_can_start(&mut self, e: &EntityBase, l: &mut LivingBase, nav: &Navigation, goal: &mut TargetGoal) -> bool {
        match goal {
            TargetGoal::Revenge { last_attacked_time, .. } => l.last_attacked_time != *last_attacked_time && self.track_can_target(e, l, l.attacker, false),
            TargetGoal::ActiveTarget { kind, chance, check_visibility, target, .. } => {
                if *chance > 0 && l.random.next_int_bounded(*chance) != 0 {
                    return false;
                }
                match kind {
                    TargetKind::Player => {
                        let range = nav.follow_range;
                        let b = e.shape.grown(range, 4.0, range);
                        let mut found: Vec<(u64, f64)> = Vec::new();
                        let cv = *check_visibility;
                        for id in self.entities_in_box(None, &b) {
                            let Some(Entity::Player(_)) = self.entity_map.get(&id) else { continue };
                            if !self.track_can_target(e, l, Some(id), cv) {
                                continue;
                            }
                            let (tx, ty, tz, ..) = self.target_body(id).expect("a player");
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
                    // the port has no villagers: nothing to find (and no draw)
                    TargetKind::Villager => false,
                }
            }
        }
    }

    /// `RevengeGoal.start` / `ActiveTargetGoal.start`, then `TrackTargetGoal.start`.
    fn target_goal_start(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, nav: &Navigation, kind: MobKind, goal: &mut TargetGoal) {
        assert!(!matches!(kind, MobKind::Skeleton | MobKind::Creeper), "a skeleton / creeper targeting a player is not ported");
        match goal {
            TargetGoal::Revenge { call_others, last_attacked_time, time_without_visibility } => {
                m.attack_target = l.attacker;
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
                                o.mob.attack_target = l.attacker;
                            }
                        }
                    }
                }
                *time_without_visibility = 0;
            }
            TargetGoal::ActiveTarget { target, time_without_visibility, .. } => {
                m.attack_target = *target;
                *time_without_visibility = 0;
            }
        }
    }

    /// `MobEntity.targetSelector.tick()`: `GoalSelector.tick` over the target goals (they have no `tick` of their own).
    pub(super) fn target_selector_tick(&mut self, e: &EntityBase, l: &mut LivingBase, m: &mut MobBase, nav: &Navigation, kind: MobKind, ts: &mut TargetSelector) {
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
                    m.attack_target = None;
                    ts.active.remove(pos);
                }
                if Self::target_can_use(ts, i) && self.target_goal_can_start(e, l, nav, &mut ts.goals[i].1) {
                    to_start.push(i);
                    ts.active.push(i);
                }
            }
        } else {
            let mut k = 0;
            while k < ts.active.len() {
                let i = ts.active[k];
                if !self.target_goal_should_continue(e, l, m, nav, &mut ts.goals[i].1) {
                    m.attack_target = None;
                    ts.active.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        for i in to_start {
            self.target_goal_start(e, l, m, nav, kind, &mut ts.goals[i].1);
        }
    }
}
