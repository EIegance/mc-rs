//! The target selector of a mob (`MobEntity.targetSelector`, D117): `RevengeGoal` and `ActiveTargetGoal` over
//! `TrackTargetGoal`, ticked by the same `GoalSelector.tick` logic as the goal selector (every third tick all goals are
//! re-checked in order, otherwise only the active ones continue), before the goal selector. Also `MobEntity.canSee`
//! and `getSafeFallDistance`.
//!
//! D157: the iron golem's target goals (`TrackIronGolemTargetGoal`, `ActiveTargetGoal` on monsters with
//! `checkCanNavigate`), `TrackTargetGoal.canTarget`'s `canAttack(class)` (a player-created golem never attacks players),
//! the village restriction (`isValidGoalTarget`) and `checkCanNavigate`.
//!
//! The visibility cache (`MobVisibilityCache`, cleared at the start of each `serverTickAi`) only memoises `canSee` within
//! a tick, in which neither the mob nor its target moves: it is not modelled, every query traces the ray.

use super::*;
use super::ai::Navigation;
use super::mobs::AnimalCtx;
use crate::entity::{Aabb, Entity, EntityBase, LivingBase, MobBase, MobKind, TameState, TargetGoal, TargetKind, TargetSelector};
use crate::dmd_ext::DmdMobState;
use crate::math_helper::floor_d;

/// `Monster.FILTER`: the mobs that implement `Monster`.
pub(super) fn is_monster_kind(k: MobKind) -> bool {
    // (a zombie pigman is a `ZombieEntity`, the dragon `implements Monster`: P13's open item "the golem draws one more Random value once a
    // pigman is in range" was these two missing from the list)
    matches!(
        k,
        MobKind::Zombie
            | MobKind::ZombiePigman
            | MobKind::Skeleton
            | MobKind::Creeper
            | MobKind::Spider
            | MobKind::CaveSpider
            | MobKind::Silverfish
            | MobKind::Witch
            | MobKind::Slime
            | MobKind::MagmaCube
            | MobKind::Enderman
            | MobKind::Ghast
            | MobKind::Blaze
            | MobKind::EnderDragon
            | MobKind::Wither
    )
}

impl World {
    /// A living entity's position, eye height (a server player's `getEyeHeight()` is 1.62F), box bottom and width.
    pub(super) fn target_body(&self, id: u64) -> Option<(f64, f64, f64, f32, f64, f32)> {
        match self.entity_or_ghost(id) {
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
        // (the two end points are `getVec3dPool().create(..)`)
        self.vec3_pool.create_n(2);
        self.ray_trace(from, to).is_none()
    }

    /// `MobVisibilityCache.canSee(entity)`: the goals ask the mob's cache, which keeps this tick's answers (it is cleared at the start
    /// of the mob's `serverTickAi`).
    pub(super) fn mob_can_see_cached(&mut self, e: &EntityBase, l: &LivingBase, target: u64) -> bool {
        if let Some(c) = self.mob_visibility.get(&e.id).and_then(|v| v.iter().find(|c| c.0 == target)) {
            return c.1;
        }
        let seen = self.mob_can_see(e, l, target);
        self.mob_visibility.entry(e.id).or_default().push((target, seen));
        seen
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

    /// `TrackTargetGoal.canTarget(target, false)`: alive, not itself, an attackable class, not the owner's (a tamed pet), not
    /// a creative player, inside the mob's village restriction, in sight if `check_visibility`, and - with `nav_state`
    /// (`checkCanNavigate`: the goal's `canNavigateFlag` and `checkCanNavigateCooldown`) - reachable within 1.5 blocks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn track_can_target(
        &mut self,
        e: &EntityBase,
        l: &mut LivingBase,
        m: &MobBase,
        nav: &Navigation,
        ax: &AnimalCtx,
        target: Option<u64>,
        check_visibility: bool,
        nav_state: Option<(&mut i32, &mut i32)>,
    ) -> bool {
        let Some(t) = target else { return false };
        if t == e.id {
            return false;
        }
        if !self.entity_alive(t) {
            return false;
        }
        match self.entity_map.get(&t) {
            // MobEntity.canAttack(class): creepers and ghasts are never attacked
            // (VOX-GUARD-DEFEND-2: an archer guard of the overhaul shoots them)
            Some(Entity::PathMob(o)) if o.kind == MobKind::Creeper && !(self.vox.is_some() && self.vox_menace_shoots_creepers(ax)) => return false,
            // IronGolemEntity.canAttack: a player-created golem never attacks players
            Some(Entity::Player(_)) if ax.kind == MobKind::IronGolem && l.golem_player_created => return false,
            _ => {}
        }
        if !ax.tame.owner.is_empty() {
            // a tameable mob with an owner: not its owner's other pets, not the owner
            if matches!(self.entity_map.get(&t), Some(Entity::PathMob(o)) if o.kind == MobKind::Wolf && o.tame.owner == ax.tame.owner) {
                return false;
            }
            if self.tame_owner(&ax.tame) == Some(t) {
                return false;
            }
        } else if matches!(self.entity_map.get(&t), Some(Entity::Player(p)) if p.abilities.invulnerable) {
            // a player with abilities.invulnerable (creative) is not targeted
            return false;
        }
        let (tx, ty, tz, _, min_y, _) = self.target_body(t).expect("an alive target has a body");
        // VOX hostile villages (alpha 2, E5): a villager that targets a player is a bandit, in range and inside the village bounds
        // (H3, user 2026-11-16: or a guard defending its village from a player that is not on its Ledger and attacked it)
        if ax.kind == MobKind::Villager && self.vox.is_some() && matches!(self.entity_map.get(&t), Some(Entity::Player(_))) && !self.vox_bandit_may_target(e, ax, tx, tz) && !self.vox_guard_defends(l, ax, t) {
            return false;
        }
        // VOX H3 (F4): a villager that is no bandit never takes a villager of its own side or a golem as its target (a stray arrow starts no feud)
        if ax.kind == MobKind::Villager && self.vox.is_some() && !self.vox_may_target_ally(ax, t) {
            return false;
        }
        // isValidGoalTarget: the village restriction
        if !self.vox_goal_target_ok(ax, floor_d(tx), floor_d(ty), floor_d(tz)) {
            return false;
        }
        // Dynamic Mob Difficulty (`tracking.hear-range`): a player of a tracking level close by is noticed without line of sight
        if check_visibility && !self.dmd_hears(e, ax.dmd.as_ref(), t) && !self.mob_can_see_cached(e, l, t) {
            return false;
        }
        if let Some((flag, cooldown)) = nav_state {
            *cooldown -= 1;
            if *cooldown <= 0 {
                *flag = 0;
            }
            if *flag == 0 {
                // canNavigateToTarget
                *cooldown = 10 + l.random.next_int_bounded(5);
                let safe_fall = self.mob_safe_fall(l, m.attack_target);
                let path = self.nav_find_path_entity(e, l, nav, (tx, min_y, tz), safe_fall);
                let ok = match path {
                    None => false,
                    Some(p) => match p.nodes.get((p.length as usize).wrapping_sub(1)).filter(|_| p.length > 0) {
                        None => false,
                        Some(&(nx, _, nz)) => {
                            let (dx, dz) = (nx - floor_d(tx), nz - floor_d(tz));
                            (dx * dx + dz * dz) as f64 <= 2.25
                        }
                    },
                };
                *flag = if ok { 1 } else { 2 };
            }
            if *flag == 2 {
                return false;
            }
        }
        true
    }

    /// `TrackTargetGoal.shouldContinue()`.
    #[allow(clippy::too_many_arguments)]
    fn track_should_continue(&mut self, e: &EntityBase, l: &LivingBase, m: &MobBase, check_visibility: bool, time_without_visibility: &mut i32, dmd: Option<DmdMobState>, hunter: bool) -> bool {
        let Some(t) = m.attack_target else { return false };
        if !self.entity_alive(t) {
            return false;
        }
        // DEEP-HUNT: a hunter keeps a player of the Deep within 40 blocks, in view or not, whatever its follow range
        if hunter && self.deep_hunt_keeps(e, t) {
            *time_without_visibility = 0;
            return true;
        }
        let range = l.follow_range();
        let (tx, ty, tz, ..) = self.target_body(t).expect("an alive target has a body");
        let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
        // (VOX review 1124 #2: a guard keeps the threat its village's board pulls it to beyond its range; it was dropped and taken again every 3 ticks)
        if dx * dx + dy * dy + dz * dz > range * range && !(self.vox.is_some() && self.vox_board_of(e.id).and_then(|b| b.assigned(e.id)) == Some(t)) {
            return false;
        }
        // Dynamic Mob Difficulty (design 4.2): a target of a tracking level is kept `tracking.memory-ticks` instead of 60 unseen ticks,
        // but not beyond `tracking.max-distance`; a heard player is not asked for sight
        let tracking = dmd.filter(|s| s.tracking).and(self.dmd.as_deref()).map(|d| (d.config.tracking_memory_ticks, d.config.tracking_max_distance));
        // DMD-AI (plan 2.5): the smarter pursuit keeps an unseen target `ai.memory-ticks` (it walks to where it last saw it)
        let ai_memory = dmd.filter(|s| s.ai).and(self.dmd.as_deref()).map_or(0, |d| d.config.ai_memory_ticks);
        if check_visibility && !(tracking.is_some() && self.dmd_hears(e, dmd.as_ref(), t)) {
            if self.mob_can_see_cached(e, l, t) {
                *time_without_visibility = 0;
            } else {
                *time_without_visibility += 1;
                if *time_without_visibility > tracking.map_or(60, |t| t.0).max(ai_memory) {
                    return false;
                }
                if let Some((_, max_distance)) = tracking {
                    if dx * dx + dy * dy + dz * dz > max_distance * max_distance {
                        return false;
                    }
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

    #[allow(clippy::too_many_arguments)]
    fn target_goal_should_continue(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, goal: &mut TargetGoal, dmd: Option<DmdMobState>, hunter: bool, guard: bool) -> bool {
        if guard {
            // VOX-COMBAT (items 20-22): a guard's monster and revenge goals keep a target out of sight only close by, and hands over a monster that has too many guards
            if let TargetGoal::ActiveMonster { time_without_visibility, .. } | TargetGoal::Revenge { time_without_visibility, .. } = goal {
                return self.track_should_continue(e, l, m, false, &mut 0, dmd, hunter) && self.vox_guard_target_keep(e, l, m, nav, ax, time_without_visibility);
            }
        }
        match goal {
            TargetGoal::Revenge { time_without_visibility, .. }
            | TargetGoal::AttackWithOwner { time_without_visibility, .. }
            | TargetGoal::OwnerHurt { time_without_visibility, .. }
            | TargetGoal::ActiveNonUndead { time_without_visibility, .. }
            | TargetGoal::TrackIronGolem { time_without_visibility, .. } => self.track_should_continue(e, l, m, false, time_without_visibility, dmd, hunter),
            TargetGoal::ActiveTarget { check_visibility, time_without_visibility, .. }
            | TargetGoal::UntamedActiveTarget { check_visibility, time_without_visibility, .. }
            | TargetGoal::ActiveMonster { check_visibility, time_without_visibility, .. } => {
                let cv = *check_visibility;
                self.track_should_continue(e, l, m, cv, time_without_visibility, dmd, hunter)
            }
        }
    }

    /// `RevengeGoal.canStart` / `ActiveTargetGoal.canStart` / `TrackIronGolemTargetGoal.canStart`.
    #[allow(clippy::too_many_arguments)]
    fn target_goal_can_start(&mut self, e: &EntityBase, l: &mut LivingBase, m: &MobBase, nav: &Navigation, ax: &AnimalCtx, goal: &mut TargetGoal) -> bool {
        match goal {
            TargetGoal::Revenge { last_attacked_time, .. } => {
                let attacker = l.attacker;
                // VOX-COMBAT (item 22): a guard striking one monster is not turned round by a second one's blow (it answers it when the first is dead)
                let guard = self.vox.is_some() && super::vox::combat::is_guard(ax);
                if l.last_attacked_time != *last_attacked_time && guard && self.vox_guard_keeps_focus(e, l, m, nav, ax, attacker) {
                    return false;
                }
                let ok = l.last_attacked_time != *last_attacked_time && self.track_can_target(e, l, m, nav, ax, attacker, false, None);
                if ok && guard {
                    self.vox_guard_retargeted(e.id, m.attack_target, attacker);
                }
                ok
            }
            TargetGoal::TrackIronGolem { target, nav_flag, nav_cooldown, .. } => {
                // the golem's village (the field, whatever the collection says now)
                let Some(v) = ax.vil.village else { return false };
                if self.vox.is_some() && ax.kind == MobKind::Villager {
                    // VOX H3: a guard's own goal: the nearest player on the village aggressor list (`vox_guard_defends` screens the Ledger)
                    *target = self.vox_nearest_aggressor(e, ax);
                    let t = *target;
                    return self.track_can_target(e, l, m, nav, ax, t, false, Some((nav_flag, nav_cooldown)));
                }
                *target = self.village_nearest_attacker(v, e);
                let t = *target;
                if !self.track_can_target(e, l, m, nav, ax, t, false, Some((nav_flag, nav_cooldown))) {
                    if l.random.next_int_bounded(20) == 0 {
                        *target = self.village_nearest_player(v, e);
                        let t = *target;
                        return self.track_can_target(e, l, m, nav, ax, t, false, Some((nav_flag, nav_cooldown)));
                    }
                    false
                } else {
                    true
                }
            }
            TargetGoal::AttackWithOwner { last_time, target, .. } => {
                if !ax.tame.tamed {
                    return false;
                }
                let Some(owner) = self.tame_owner(&ax.tame) else { return false };
                let Some(Entity::Player(o)) = self.entity_map.get(&owner) else { return false };
                *target = o.living.attacker;
                let time = o.living.last_attacked_time;
                let t = *target;
                time != *last_time && self.track_can_target(e, l, m, nav, ax, t, false, None) && self.wolf_should_attack(target.expect("a target"), owner)
            }
            TargetGoal::OwnerHurt { last_time, target, .. } => {
                if !ax.tame.tamed {
                    return false;
                }
                let Some(owner) = self.tame_owner(&ax.tame) else { return false };
                let Some(Entity::Player(o)) = self.entity_map.get(&owner) else { return false };
                *target = o.living.last_attacked_mob;
                let time = o.living.last_attack_time;
                let t = *target;
                time != *last_time && self.track_can_target(e, l, m, nav, ax, t, false, None) && self.wolf_should_attack(target.expect("a target"), owner)
            }
            TargetGoal::UntamedActiveTarget { kind, chance, check_visibility, target, time_without_visibility } => {
                if ax.tame.tamed {
                    return false;
                }
                let mut g = TargetGoal::ActiveTarget { kind: *kind, chance: *chance, check_visibility: *check_visibility, target: *target, time_without_visibility: *time_without_visibility };
                let started = self.target_goal_can_start(e, l, m, nav, ax, &mut g);
                if let TargetGoal::ActiveTarget { target: t, .. } = g {
                    *target = t;
                }
                started
            }
            TargetGoal::ActiveNonUndead { target, .. } => {
                // ActiveTargetGoal(chance 0, no visibility, no navigation check): the mobs (MobEntity) in the box grown by the follow
                // range that are not undead and can be targeted, sorted by distance (stable)
                let range = l.follow_range();
                let b = e.shape.grown(range, 4.0, range);
                let mut found: Vec<(u64, f64)> = Vec::new();
                for id in self.entities_in_box_of(None, &b, section_class::MOB) {
                    if !matches!(self.entity_map.get(&id), Some(Entity::PathMob(o)) if !o.living.is_undead()) && !matches!(self.entity_map.get(&id), Some(Entity::Bat(_))) {
                        continue;
                    }
                    if !self.track_can_target(e, l, m, nav, ax, Some(id), false, None) {
                        continue;
                    }
                    let (tx, ty, tz, ..) = self.target_body(id).expect("a candidate");
                    let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
                    found.push((id, dx * dx + dy * dy + dz * dz));
                }
                found.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                match found.first() {
                    Some(&(id, _)) => {
                        *target = Some(id);
                        true
                    }
                    None => false,
                }
            }
            TargetGoal::ActiveMonster { check_visibility, check_can_navigate, target, nav_flag, nav_cooldown, .. } => {
                if self.vox.is_some() && super::vox::combat::is_guard(ax) {
                    // VOX-COMBAT (items 20, 21): a guard's choice - its detection range by level, sight beyond 8 blocks, the monsters with room and near villagers first
                    *target = self.vox_guard_target_pick(e, l, m, nav, ax, nav_flag, nav_cooldown);
                    return target.is_some();
                }
                // ActiveTargetGoal(chance 0): getEntitiesOfType(MobEntity.class, box grown by the follow range) filtered by
                // Monster.FILTER and canTarget, sorted by distance (stable)
                let range = l.follow_range();
                let b = e.shape.grown(range, 4.0, range);
                let (cv, cn) = (*check_visibility, *check_can_navigate);
                let mut found: Vec<(u64, f64)> = Vec::new();
                for id in self.entities_in_box_of(None, &b, section_class::MOB) {
                    if !matches!(self.entity_map.get(&id), Some(Entity::PathMob(o)) if is_monster_kind(o.kind) && !o.living.minion && !(ax.kind == MobKind::Villager && matches!(o.kind, MobKind::Creeper | MobKind::Enderman))) {
                        continue;
                    }
                    let state = if cn { Some((&mut *nav_flag, &mut *nav_cooldown)) } else { None };
                    if !self.track_can_target(e, l, m, nav, ax, Some(id), cv, state) {
                        continue;
                    }
                    let (tx, ty, tz, ..) = self.target_body(id).expect("a candidate");
                    let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
                    found.push((id, dx * dx + dy * dy + dz * dz));
                }
                found.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
                match found.first() {
                    Some(&(id, _)) => {
                        *target = Some(id);
                        true
                    }
                    None => false,
                }
            }
            TargetGoal::ActiveTarget { kind, chance, check_visibility, target, .. } => {
                if *chance > 0 && l.random.next_int_bounded(*chance) != 0 {
                    return false;
                }
                match kind {
                    TargetKind::Player | TargetKind::Sheep | TargetKind::Villager | TargetKind::Chicken => {
                        let range = l.follow_range();
                        // Dynamic Mob Difficulty (design 4.1): with a detection bonus online the query is wider and each player is
                        // tested against the range of his own level; otherwise vanilla's box
                        let wide = *kind == TargetKind::Player && self.dmd_detects(ax.dmd.as_ref());
                        let reach = if wide { range + self.dmd.as_deref().map_or(0.0, |d| d.max_detect_bonus) } else { range };
                        let b = e.shape.grown(reach, 4.0, reach);
                        let mut found: Vec<(u64, f64)> = Vec::new();
                        let cv = *check_visibility;
                        let want_sheep = *kind == TargetKind::Sheep;
                        let want_villager = *kind == TargetKind::Villager;
                        let want_chicken = *kind == TargetKind::Chicken;
                        let mask = if want_sheep || want_villager || want_chicken { section_class::MOB } else { section_class::PLAYER };
                        for id in self.entities_in_box_of(None, &b, mask) {
                            match self.entity_map.get(&id) {
                                Some(Entity::Player(_)) if !want_sheep && !want_villager && !want_chicken => {}
                                Some(Entity::PathMob(o)) if want_chicken && o.kind == MobKind::Chicken => {}
                                Some(Entity::PathMob(o)) if want_sheep && o.kind == MobKind::Sheep => {}
                                Some(Entity::PathMob(o)) if want_villager && o.kind == MobKind::Villager => {}
                                _ => continue,
                            }
                            if wide && !self.dmd_player_in_reach(e, range, id) {
                                continue;
                            }
                            if !self.track_can_target(e, l, m, nav, ax, Some(id), cv, None) {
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
                    TargetKind::Monster => unreachable!("monster targets are ActiveMonster goals"),
                }
            }
        }
    }

    /// `RevengeGoal.start` / `ActiveTargetGoal.start`, then `TrackTargetGoal.start`.
    #[allow(clippy::too_many_arguments)]
    fn target_goal_start(&mut self, e: &EntityBase, l: &LivingBase, m: &mut MobBase, kind: MobKind, tame: &mut TameState, goal: &mut TargetGoal) {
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
                    let range = l.follow_range();
                    let b = Aabb::new(e.x, e.y, e.z, e.x + 1.0, e.y + 1.0, e.z + 1.0).grown(range, 10.0, range);
                    for id in self.entities_in_box_of(None, &b, section_class::MOB) {
                        if id == e.id {
                            continue;
                        }
                        // getEntitiesOfType(mob.getClass(), box): this mob's own class; not on the attacker's team (only a
                        // tamed pet has one: its owner's)
                        let same_team = match (self.entity_map.get(&id), l.attacker) {
                            (Some(Entity::PathMob(o)), Some(a)) => self.pet_in_same_team(&o.tame, a),
                            _ => false,
                        };
                        if let Some(Entity::PathMob(o)) = self.entity_map.get_mut(&id) {
                            // (VOX-CLERIC-SUMMON, audit 1124 S1: an idle spectral minion is not called by the zombies' revenge; false for every vanilla mob)
                            if o.kind == kind && o.mob.attack_target.is_none() && !same_team && !o.living.minion {
                                Self::wolf_set_attack_target(&mut o.mob, &mut o.tame, o.kind == MobKind::Wolf, l.attacker);
                            }
                        }
                    }
                }
                *time_without_visibility = 0;
            }
            TargetGoal::TrackIronGolem { target, time_without_visibility, nav_flag, nav_cooldown } => {
                // start(): the golem's attack target, then TrackTargetGoal.start
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                *nav_flag = 0;
                *nav_cooldown = 0;
                *time_without_visibility = 0;
            }
            TargetGoal::ActiveMonster { target, time_without_visibility, nav_flag, nav_cooldown, .. } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                *nav_flag = 0;
                *nav_cooldown = 0;
                *time_without_visibility = 0;
            }
            TargetGoal::ActiveNonUndead { target, time_without_visibility } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                *time_without_visibility = 0;
            }
            TargetGoal::ActiveTarget { target, time_without_visibility, .. } | TargetGoal::UntamedActiveTarget { target, time_without_visibility, .. } => {
                Self::wolf_set_attack_target(m, tame, wolf, *target);
                *time_without_visibility = 0;
            }
        }
    }

    /// `MobEntity.targetSelector.tick()`: `GoalSelector.tick` over the target goals (they have no `tick` of their own).
    pub(super) fn target_selector_tick(&mut self, e: &EntityBase, l: &mut LivingBase, m: &mut MobBase, nav: &Navigation, ax: &mut AnimalCtx, ts: &mut TargetSelector) {
        // VOX hostile villages (alpha 2, E5): a bandit's cure, surrender and first look at its village
        if ax.kind == MobKind::Villager && self.vox.is_some() && ax.vil.vox.as_deref().is_some_and(|v| v.bandit || v.activity == crate::vox_ext::act::SURRENDER) {
            self.vox_bandit_tick(e, l, m, ax, ts);
        }
        if ts.goals.is_empty() {
            return;
        }
        let kind = ax.kind;
        // (VOX-COMBAT: a guard of the overhaul keeps its monster target by its own rules)
        let guard = self.vox.is_some() && super::vox::combat::is_guard(ax);
        let mut to_start = Vec::new();
        let t = ts.ticks;
        ts.ticks += 1;
        if t % 3 == 0 {
            for i in 0..ts.goals.len() {
                if let Some(pos) = ts.active.iter().position(|&a| a == i) {
                    if Self::target_can_use(ts, i) && self.target_goal_should_continue(e, l, m, nav, ax, &mut ts.goals[i].1, ax.dmd, ax.hunter, guard) {
                        continue;
                    }
                    // TrackTargetGoal.stop
                    Self::wolf_set_attack_target(m, &mut ax.tame, kind == MobKind::Wolf, None);
                    ts.active.remove(pos);
                }
                if Self::target_can_use(ts, i)
                    && (self.target_goal_can_start(e, l, m, nav, ax, &mut ts.goals[i].1) || (ax.hunter && self.deep_hunt_acquire(e, l, m, nav, ax, t / 3, &mut ts.goals[i].1)))
                {
                    to_start.push(i);
                    ts.active.push(i);
                }
            }
        } else {
            let mut k = 0;
            while k < ts.active.len() {
                let i = ts.active[k];
                if !self.target_goal_should_continue(e, l, m, nav, ax, &mut ts.goals[i].1, ax.dmd, ax.hunter, guard) {
                    Self::wolf_set_attack_target(m, &mut ax.tame, kind == MobKind::Wolf, None);
                    ts.active.remove(k);
                } else {
                    k += 1;
                }
            }
        }
        for i in to_start {
            self.target_goal_start(e, l, m, kind, &mut ax.tame, &mut ts.goals[i].1);
        }
    }
}
