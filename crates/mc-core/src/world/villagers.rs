//! Villagers and villages, bug-for-bug: `VillagerEntity` (its constructor, the village lookup of `mobAiTick`, the
//! level-up after a trade), the village goals (flee zombies, stay indoors, restrict / open doors, mating, caravans,
//! look at / go to entities), and `SavedVillageData.tick` (doors found around villagers, stale doors, the iron golem
//! count, the population).
//!
//! Not ported (panics): an iron golem spawning in a village (the entity), the village siege's zombies (vanilla never
//! finds a spawn position either), villagers killed or hurt (reputations), zombie conversion.

// `!(a > b)` as vanilla writes it (floats); the iron golem search takes the goal's six numbers
#![allow(clippy::neg_cmp_op_on_partial_ord, clippy::too_many_arguments)]

use super::mobs::AnimalCtx;
use super::*;
use crate::entity::{Entity, EntityBase, Goal, LivingBase, LookClass, MobKind, PathMob};
use crate::math_helper::floor_d;
use crate::village::{vec3i_squared_distance, VillageDoor};
use super::ai::{LookControl, Navigation};

/// `Entity.squaredDistanceTo(x, y, z)`.
fn sq_dist(e: &EntityBase, x: f64, y: f64, z: f64) -> f64 {
    let (dx, dy, dz) = (e.x - x, e.y - y, e.z - z);
    dx * dx + dy * dy + dz * dz
}

impl World {
    /// `new VillagerEntity(world, profession)`.
    pub fn new_villager(&mut self, profession: i32, x: f64, y: f64, z: f64) -> PathMob {
        let mut m = self.new_animal(MobKind::Villager, x, y, z);
        m.vil.profession = profession;
        m
    }

    /// `StructurePiece.spawnVillagers`' body for one villager: `setPositionAndAngles(x + 0.5, y, z + 0.5, 0, 0)` and
    /// `addEntity`. The block position is logged in [`World::spawned_villagers`] when its chunk is loaded (the oracle's
    /// `worldvillager` records).
    pub fn village_spawn_villager(&mut self, x: i32, y: i32, z: i32, profession: i32) -> Option<u64> {
        let (fx, fy, fz) = (x as f64 + 0.5, y as f64, z as f64 + 0.5);
        if self.is_chunk_loaded_at(floor_d(fx / 16.0), floor_d(fz / 16.0)) {
            self.spawned_villagers.push((x, y, z, profession));
        }
        if !self.populate_entities {
            return None;
        }
        let mut m = self.new_villager(profession, fx, fy, fz);
        Self::set_position_and_angles(&mut m.base, &mut m.living, fx, fy, fz, 0.0, 0.0);
        if let Some(cfg) = self.vox.as_ref().map(|v| v.cfg.clone()) {
            // VOX: a villager of a new village is jobless in the default look, has no family limit and may be a nitwit (1 in
            // `jobs.nitwit-one-in`); the vanilla profession int becomes the generic look (VOX-JOBLESS)
            let _ = &cfg;
            self.vox_jobless_spawn(&mut m);
        }
        self.add_entity_id(Entity::PathMob(Box::new(m)))
    }

    /// The entity ids of a class whose box meets `b`, in `getEntitiesOfType` order.
    pub(super) fn entities_of_class(&self, class: LookClass, b: &crate::entity::Aabb) -> Vec<u64> {
        let mask = if class == LookClass::Player { section_class::PLAYER } else { section_class::MOB };
        self.entities_in_box_of(None, b, mask)
            .into_iter()
            .filter(|id| match (class, self.entity_map.get(id)) {
                (LookClass::Player, Some(Entity::Player(_))) => true,
                (LookClass::Villager, Some(Entity::PathMob(m))) => m.kind == MobKind::Villager,
                (LookClass::Mob, Some(Entity::PathMob(_) | Entity::Bat(_))) => true,
                (LookClass::IronGolem, Some(Entity::PathMob(m))) => m.kind == MobKind::IronGolem,
                _ => false,
            })
            .collect()
    }

    /// `World.getNearestEntity(type, bounds, entity)`: the nearest but the entity itself (the last of equals).
    pub(super) fn nearest_entity_of_class(&self, e: &EntityBase, class: LookClass, b: &crate::entity::Aabb) -> Option<u64> {
        let mut best = None;
        let mut best_d = f64::MAX;
        for id in self.entities_of_class(class, b) {
            if id == e.id {
                continue;
            }
            let o = self.entity_map[&id].base();
            let d = sq_dist(e, o.x, o.y, o.z);
            if !(d > best_d) {
                best = Some(id);
                best_d = d;
            }
        }
        best
    }

    /// `Entity.squaredDistanceTo(entity)` of an entity in the world.
    fn sq_dist_to_id(&self, e: &EntityBase, id: u64) -> f64 {
        match self.entity_or_ghost(id) {
            Some(o) => {
                let o = o.base();
                sq_dist(e, o.x, o.y, o.z)
            }
            // an entity that left the world keeps its last position
            None => {
                // (a position that is not known any more: out of reach of everything)
                match self.removed_positions.get(&id) {
                    Some(p) => sq_dist(e, p.0, p.1, p.2),
                    None => f64::INFINITY,
                }
            }
        }
    }

    // ---- goals

    pub(super) fn vil_goal_can_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &Navigation, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        let (fx, fy, fz) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        match goal {
            Goal::FleeZombie { .. } if self.vox.is_some() && ax.vil.vox.as_ref().is_some_and(|v| v.prof == crate::vox_ext::Prof::Guard) => false,
            // VOX-HOUSE-SAFETY: a villager in an infested house with the way out free goes to a safe house instead of fleeing about the room
            Goal::FleeZombie { class, .. } if *class == crate::entity::FleeClass::Zombie && self.vox.is_some() && self.vox_menace_flee_yields(e, ax) => false,
            Goal::FleeZombie { class, range, target, path, .. } => {
                let first = if *class == crate::entity::FleeClass::Player {
                    // a tamed pet does not flee; else the nearest player within the range (no filter)
                    if ax.tame.tamed {
                        return false;
                    }
                    *target = self.nearest_player(e.x, e.y, e.z, *range as f64);
                    let Some(p) = *target else { return false };
                    p
                } else {
                    let b = e.shape.grown(*range as f64, 3.0, *range as f64);
                    let want = *class;
                    let mut list: Vec<u64> = self.entities_in_box_of_by(None, &b, section_class::FLEE, |e| match (want, e) {
                        // getEntitiesOfType(ZombieEntity.class): a zombie pigman is a zombie too
                        (crate::entity::FleeClass::Zombie, Entity::PathMob(m)) => matches!(m.kind, MobKind::Zombie | MobKind::ZombiePigman),
                        (crate::entity::FleeClass::Ocelot, Entity::PathMob(m)) => m.kind == MobKind::Ocelot,
                        _ => false,
                    });
                    // (VOX-GUARD-DEFEND-2: a villager of the overhaul also flees a hissing creeper, or one that hunts a villager)
                    if want == crate::entity::FleeClass::Zombie && self.vox.is_some() {
                        list.extend(self.vox_menace_flee_creepers(e, f64::from(*range)));
                    }
                    // the entity filter: alive and seen (the visibility cache only holds this tick's answers)
                    let mut seen = Vec::new();
                    for id in list {
                        if self.entity_alive(id) && self.mob_can_see_cached(e, l, id) {
                            seen.push(id);
                        }
                    }
                    let Some(&first) = seen.first() else { return false };
                    *target = Some(first);
                    first
                };
                let t = self.entity_map[&first].base();
                let (tx, ty, tz) = (t.x, t.y, t.z);
                // getTargetAwayFromEntity: the offset is the mob's position less the zombie's
                let so = (e.x - tx, e.y - ty, e.z - tz);
                // (the mob's own getPathfindingFavor: a villager's is 0, a creeper's a monster's, an ocelot's an animal's)
                let kind = ax.kind;
                // (`getVec3dPool().create(target.x, target.y, target.z)`)
                self.vec3_pool.create_n(1);
                let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 16, 7, Some(so), move |w, x, y, z| match kind {
                    MobKind::Creeper => w.monster_pathfinding_favor(x, y, z),
                    MobKind::Ocelot => w.animal_pathfinding_favor(x, y, z),
                    _ => 0.0f32,
                }) else {
                    return false;
                };
                let (px, py, pz) = (x as f64, y as f64, z as f64);
                let t = self.entity_map[&first].base();
                let d_target = {
                    let (dx, dy, dz) = (t.x - px, t.y - py, t.z - pz);
                    dx * dx + dy * dy + dz * dz
                };
                let d_mob = {
                    let (dx, dy, dz) = (t.x - e.x, t.y - e.y, t.z - e.z);
                    dx * dx + dy * dy + dz * dz
                };
                if d_target < d_mob {
                    return false;
                }
                *path = self.nav_find_path_xyz(e, l, nav, px, py, pz, ax.safe_fall);
                match path {
                    None => false,
                    // Path.isOnTarget: the last node's x and z
                    Some(p) => p.length > 0 && p.nodes[p.length as usize - 1].0 == px as i32 && p.nodes[p.length as usize - 1].2 == pz as i32,
                }
            }
            Goal::VoxSchedule { .. } => self.vox_goal_can_start(e, goal, ax),
            // VOX-FUSE-TRADE: a lit creeper within the flee range wins over the trade stop (it holds the move controls at the same priority as the flee: nobody is pinned in a blast)
            Goal::StopFollowingCustomer if self.vox.is_some() && !self.vox_menace_flee_creepers(e, 8.0).is_empty() => false,
            Goal::StopFollowingCustomer => {
                if !(l.is_alive(e)) || l.in_water || !e.on_ground || e.damaged {
                    return false;
                }
                let Some(c) = ax.vil.customer else { return false };
                if self.sq_dist_to_id(e, c) > 16.0 {
                    return false;
                }
                // `customer.menu instanceof InventoryMenu`: every menu is one
                true
            }
            Goal::StayIndoors { door, x, y } => {
                // (`(!isSunny() || isRaining()) && !dimension.noSky`: the Nether and the End draw nothing here)
                if (self.ambient_darkness < 4 && !self.is_raining()) || !self.has_sky_light {
                    return false;
                }
                if l.random.next_int_bounded(50) != 0 {
                    return false;
                }
                if *x != -1 && sq_dist(e, *x as f64, e.y, *y as f64) < 4.0 {
                    return false;
                }
                let Some(v) = self.villages.nearest_village(fx, fy, fz, 14) else { return false };
                *door = self.villages.nearest_ticking_door(v, fx, fy, fz);
                // (VOX-GUARD-DEFEND-2: not into a house with a monster in it or at its door)
                if self.vox.is_some() && door.is_some_and(|d| self.vox_menace_door_infested(d)) {
                    return false;
                }
                door.is_some()
            }
            // AI-2: a VOX villager on an errand is not shut in
            Goal::RestrictOpenDoor { .. } if self.vox_errand_active(ax) => false,
            Goal::RestrictOpenDoor { door } => {
                if self.ambient_darkness < 4 {
                    return false;
                }
                let Some(v) = self.villages.nearest_village(fx, fy, fz, 16) else { return false };
                *door = self.villages.nearest_door(v, fx, fy, fz);
                match *door {
                    None => false,
                    Some(d) => (self.villages.doors[d].squared_distance_to_indoors(fx, fy, fz) as f64) < 2.25,
                }
            }
            Goal::LongDoorInteract { door, .. } => {
                if !e.colliding_horizontally {
                    return false;
                }
                let Some(p) = nav.path.as_ref().filter(|p| !p.is_done() && nav.can_open_doors) else { return false };
                let n = (p.current + 2).min(p.len());
                for &(nx, ny, nz) in &p.nodes[..n] {
                    *door = (nx, ny + 1, nz);
                    if !(sq_dist(e, nx as f64, e.y, nz as f64) > 2.25) && self.get_block(nx, ny + 1, nz) == 64 {
                        return true;
                    }
                }
                *door = (fx, floor_d(e.y + 1.0), fz);
                self.get_block(door.0, door.1, door.2) == 64
            }
            Goal::WanderThroughVillage { target, .. } => {
                if ax.vil.is_valid_goal_target(fx, fy, fz) {
                    return false;
                }
                let home = ax.vil.home;
                // getTargetAwayFromPosition(entity, 16, 7, pos)
                let so = (home.0 as f64 - e.x, home.1 as f64 - e.y, home.2 as f64 - e.z);
                // (`getVec3dPool().create(home.x, home.y, home.z)`)
                self.vec3_pool.create_n(1);
                let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 16, 7, Some(so), |_w, _x, _y, _z| 0.0f32) else {
                    return false;
                };
                *target = (x as f64, y as f64, z as f64);
                true
            }
            Goal::WanderThroughVillageAtNight { friendly, path, next_door, visited, .. } => {
                // forgetOneVisitedDoor
                if visited.len() > 15 {
                    visited.remove(0);
                }
                if *friendly && self.ambient_darkness < 4 {
                    return false;
                }
                let Some(v) = self.villages.nearest_village(fx, fy, fz, 0) else { return false };
                // findUnvisitedDoor: the nearest door not visited (compared by position)
                let mut best = None;
                let mut best_d = i32::MAX;
                for &d in &self.villages.arena[v].doors {
                    let door = &self.villages.doors[d];
                    let sq = door.squared_distance_to(fx, fy, fz);
                    let seen = visited.iter().any(|&o| {
                        let od = &self.villages.doors[o];
                        od.x == door.x && od.y == door.y && od.z == door.z
                    });
                    // (VOX-GUARD-DEFEND-2: not to the door of a house with a monster in it)
                    if sq < best_d && !seen && !(self.vox.is_some() && self.vox_menace_door_infested(d)) {
                        best = Some(d);
                        best_d = sq;
                    }
                }
                *next_door = best;
                let Some(d) = best else { return false };
                let door = self.villages.doors[d].clone();
                // the doors are not opened for these paths
                let mut closed = nav.clone();
                closed.can_open_doors = false;
                *path = self.nav_find_path_xyz(e, l, &closed, door.x as f64, door.y as f64, door.z as f64, ax.safe_fall);
                if path.is_some() {
                    return true;
                }
                let so = (door.x as f64 - e.x, door.y as f64 - e.y, door.z as f64 - e.z);
                // (`getVec3dPool().create(nextDoor.x, nextDoor.y, nextDoor.z)`)
                self.vec3_pool.create_n(1);
                let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 10, 7, Some(so), |w, x, y, z| w.monster_pathfinding_favor(x, y, z)) else {
                    return false;
                };
                *path = self.nav_find_path_xyz(e, l, &closed, x as f64, y as f64, z as f64, ax.safe_fall);
                path.is_some()
            }
            Goal::VillagerMating { .. } if self.vox.is_some() => false,
            Goal::VillagerMating { mate, village, .. } => {
                if ax.age != 0 {
                    return false;
                }
                if l.random.next_int_bounded(500) != 0 {
                    return false;
                }
                *village = self.villages.nearest_village(fx, fy, fz, 0);
                let Some(v) = *village else { return false };
                if !self.mating_village_valid(v) {
                    return false;
                }
                let b = e.shape.grown(8.0, 3.0, 8.0);
                let Some(m) = self.nearest_entity_of_class(e, LookClass::Villager, &b) else { return false };
                *mate = Some(m);
                matches!(self.entity_map.get(&m), Some(Entity::PathMob(o)) if o.age == 0)
            }
            Goal::FollowGolem { .. } | Goal::MoveTowardsTarget { .. } | Goal::IronGolemLook { .. } => self.golem_goal_can_start(e, l, goal, ax),
            Goal::FormCaravan { target, .. } => {
                if ax.age >= 0 {
                    return false;
                }
                if l.random.next_int_bounded(400) != 0 {
                    return false;
                }
                let b = e.shape.grown(6.0, 3.0, 6.0);
                let mut best = f64::MAX;
                for id in self.entities_of_class(LookClass::Villager, &b) {
                    if id == e.id {
                        continue;
                    }
                    let Some(Entity::PathMob(o)) = self.entity_map.get(&id) else { continue };
                    if !o.vil.in_caravan && o.age < 0 {
                        let d = sq_dist(e, o.base.x, o.base.y, o.base.z);
                        if !(d > best) {
                            best = d;
                            *target = Some(id);
                        }
                    }
                }
                if target.is_none() && self.target_finder_ext(e, l, Some(&ax.vil), 16, 3, None, |_w, _x, _y, _z| 0.0f32).is_none() {
                    return false;
                }
                true
            }
            Goal::LookAtEntity { class, range, chance, target, .. } => {
                if *class == LookClass::Customer {
                    return match ax.vil.customer {
                        Some(c) => {
                            *target = Some(c);
                            true
                        }
                        None => false,
                    };
                }
                if l.random.next_float() >= *chance {
                    return false;
                }
                *target = if *class == LookClass::Player {
                    self.nearest_player(e.x, e.y, e.z, *range as f64)
                } else {
                    let b = e.shape.grown(*range as f64, 3.0, *range as f64);
                    self.nearest_entity_of_class(e, *class, &b)
                };
                target.is_some()
            }
            other => unreachable!("{other:?} is not a villager goal"),
        }
    }

    /// `VillagerMatingGoal.checkVillageValidity`.
    fn mating_village_valid(&self, v: usize) -> bool {
        let village = &self.villages.arena[v];
        if !village.can_mate() {
            return false;
        }
        let n = (village.doors.len() as f64 * 0.35) as i32;
        village.population_size < n
    }

    pub(super) fn vil_goal_should_continue(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &Navigation, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        let (fx, fz) = (floor_d(e.x), floor_d(e.z));
        match goal {
            // FleeEntityGoal, StayIndoorsGoal, WanderThroughVillageGoal: the navigation still runs
            Goal::FleeZombie { .. } | Goal::StayIndoors { .. } | Goal::WanderThroughVillage { .. } => !nav.is_done(),
            Goal::VoxSchedule { .. } => self.vox_goal_continue(e, goal, ax),
            Goal::WanderThroughVillageAtNight { next_door, .. } => {
                if nav.is_done() {
                    return false;
                }
                let d = &self.villages.doors[next_door.expect("started with a door")];
                let r = e.width + 4.0f32;
                sq_dist(e, d.x as f64, d.y as f64, d.z as f64) > (r * r) as f64
            }
            // Goal.shouldContinue: canStart again
            Goal::StopFollowingCustomer => self.vil_goal_can_start(e, l, nav, goal, ax),
            Goal::RestrictOpenDoor { .. } if self.vox_errand_active(ax) => false,
            Goal::RestrictOpenDoor { door } => {
                if self.ambient_darkness < 4 {
                    return false;
                }
                let d = &self.villages.doors[door.expect("started with a door")];
                !d.is_outside_village && d.is_indoors(fx, fz)
            }
            Goal::LongDoorInteract { should_close, ticks_left, should_stop, .. } => *should_close && *ticks_left > 0 && !*should_stop,
            Goal::VillagerMating { village, breed_timer, .. } => *breed_timer >= 0 && self.mating_village_valid(village.expect("started with a village")) && ax.age == 0,
            Goal::FollowGolem { .. } | Goal::MoveTowardsTarget { .. } | Goal::IronGolemLook { .. } => self.golem_goal_should_continue(e, nav, goal),
            Goal::FormCaravan { countdown, .. } => *countdown > 0,
            Goal::LookAtEntity { range, target, look_time, .. } => {
                let t = target.expect("started with a target");
                if !self.entity_alive(t) {
                    return false;
                }
                let d = self.sq_dist_to_id(e, t);
                if d > (*range * *range) as f64 {
                    false
                } else {
                    *look_time > 0
                }
            }
            other => unreachable!("{other:?} is not a villager goal"),
        }
    }

    pub(super) fn vil_goal_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::FleeZombie { slow, path, .. } => {
                let p = path.clone().expect("started with a path");
                let s = *slow;
                self.nav_move_along(e, l, nav, p, s);
            }
            Goal::StopFollowingCustomer => nav.path = None,
            // (AI-1: no search here, outside the path budget: the first goal tick walks through `vox_walk_to`; a path left by another goal is dropped.
            // AI-3: not the path of the goal this one replaced on its way to the same cell)
            // AI-2 / AI-7: the errand begins: the night door rule lets go (its goal may still run until its next check) and the walker passes fence gates
            Goal::VoxSchedule { goto, .. } => {
                ax.vil.vox_errand = true;
                nav.can_open_doors = true;
                nav.can_walk_through_doors = true;
                nav.can_pass_gates = true;
                if !self.vox_walk_continues(e.id, *goto) {
                    nav.path = None;
                }
            }
            Goal::StayIndoors { door, x, .. } => {
                *x = -1;
                let d = self.villages.doors[door.expect("started with a door")].clone();
                if sq_dist(e, d.indoors_x() as f64, d.y as f64, d.indoors_z() as f64) > 256.0 {
                    // getTargetAwayFromPosition(entity, 14, 3, the door's indoors spot)
                    let p = (d.indoors_x() as f64 + 0.5, d.indoors_y() as f64, d.indoors_z() as f64 + 0.5);
                    let so = (p.0 - e.x, p.1 - e.y, p.2 - e.z);
                    // (`getVec3dPool().create(door.indoorsX + 0.5, door.indoorsY, door.indoorsZ + 0.5)`)
                    self.vec3_pool.create_n(1);
                    if let Some((tx, ty, tz)) = self.target_finder_ext(e, l, Some(&ax.vil), 14, 3, Some(so), |_w, _x, _y, _z| 0.0f32) {
                        self.nav_move_to(e, l, nav, tx as f64, ty as f64, tz as f64, 1.0, ax.safe_fall);
                    }
                } else {
                    self.nav_move_to(e, l, nav, d.indoors_x() as f64 + 0.5, d.indoors_y() as f64, d.indoors_z() as f64 + 0.5, 1.0, ax.safe_fall);
                }
            }
            Goal::RestrictOpenDoor { .. } => {
                nav.can_open_doors = false;
                nav.can_walk_through_doors = false;
            }
            Goal::LongDoorInteract { ticks_left, door, .. } => {
                *ticks_left = 20;
                let (x, y, z) = *door;
                self.door_update_open_state_by(x, y, z, true, true);
            }
            Goal::WanderThroughVillage { speed, target } => {
                let (t, s) = (*target, *speed);
                self.nav_move_to(e, l, nav, t.0, t.1, t.2, s, ax.safe_fall);
            }
            Goal::WanderThroughVillageAtNight { speed, path, .. } => {
                let p = path.clone().expect("started with a path");
                let s = *speed;
                self.nav_move_along(e, l, nav, p, s);
            }
            Goal::VillagerMating { breed_timer, .. } => {
                *breed_timer = 300;
                ax.vil.mating = true;
            }
            Goal::FormCaravan { target, countdown, .. } => {
                if target.is_some() {
                    ax.vil.in_caravan = true;
                }
                *countdown = 1000;
            }
            Goal::LookAtEntity { look_time, .. } => *look_time = 40 + l.random.next_int_bounded(40),
            Goal::FollowGolem { .. } | Goal::MoveTowardsTarget { .. } | Goal::IronGolemLook { .. } => self.golem_goal_start(e, l, nav, goal, ax),
            other => unreachable!("{other:?} never starts"),
        }
    }

    pub(super) fn vil_goal_stop(&mut self, e: &EntityBase, goal: &mut Goal, nav: &mut Navigation, ax: &mut AnimalCtx) {
        let _ = &ax;
        match goal {
            Goal::FleeZombie { target, .. } => *target = None,
            Goal::VoxSchedule { .. } => self.vox_goal_stop(e.id, goal, nav, ax),
            Goal::StopFollowingCustomer => ax.vil.customer = None,
            Goal::StayIndoors { door, x, y } => {
                let d = &self.villages.doors[door.expect("started with a door")];
                *x = d.indoors_x();
                *y = d.indoors_z();
                *door = None;
            }
            Goal::RestrictOpenDoor { door } => {
                nav.can_open_doors = true;
                nav.can_walk_through_doors = true;
                *door = None;
            }
            Goal::LongDoorInteract { should_close, door, .. } => {
                if *should_close {
                    let (x, y, z) = *door;
                    self.door_update_open_state_by(x, y, z, false, true);
                }
            }
            Goal::WanderThroughVillage { .. } => {}
            Goal::FollowGolem { .. } | Goal::MoveTowardsTarget { .. } | Goal::IronGolemLook { .. } => self.golem_goal_stop(e, nav, goal, ax),
            Goal::WanderThroughVillageAtNight { next_door, visited, .. } => {
                let d = next_door.expect("started with a door");
                let door = &self.villages.doors[d];
                if nav.is_done() || sq_dist(e, door.x as f64, door.y as f64, door.z as f64) < 16.0 {
                    visited.push(d);
                }
            }
            Goal::VillagerMating { mate, village, .. } => {
                *village = None;
                *mate = None;
                ax.vil.mating = false;
            }
            Goal::FormCaravan { target, .. } => {
                ax.vil.in_caravan = false;
                *target = None;
            }
            Goal::LookAtEntity { target, .. } => *target = None,
            other => unreachable!("{other:?} is not a villager goal"),
        }
    }

    pub(super) fn vil_goal_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::FleeZombie { target, slow, fast, .. } => {
                let t = target.expect("active with a target");
                nav.speed = if self.sq_dist_to_id(e, t) < 49.0 { *fast } else { *slow };
            }
            Goal::RestrictOpenDoor { door } => {
                self.villages.doors[door.expect("active with a door")].restricted_ticks += 1;
            }
            Goal::LongDoorInteract { ticks_left, door, should_stop, offset_x, offset_z, .. } => {
                *ticks_left -= 1;
                // AbstractDoorInteractGoal.tick (the offsets were never set: start does not call the super's)
                let dx = (door.0 as f32 + 0.5f32) as f64 - e.x;
                let dz = (door.2 as f32 + 0.5f32) as f64 - e.z;
                let (vx, vz) = (dx as f32, dz as f32);
                let d = *offset_x * vx + *offset_z * vz;
                if d < 0.0f32 {
                    *should_stop = true;
                }
            }
            Goal::VillagerMating { mate, breed_timer, .. } => {
                *breed_timer -= 1;
                let m = mate.expect("active with a mate");
                // (a mate whose object is no longer kept stands where it left, at the eye height it had; its box is not known: `min_y` is its y)
                let body = self.target_body(m).or_else(|| {
                    let &(x, y, z) = self.removed_positions.get(&m)?;
                    Some((x, y, z, self.removed_eyes.get(&m).copied().unwrap_or(0.0f32), y, 0.0f32))
                });
                if let Some((mx, my, mz, eye, _, _)) = body {
                    look.look_at(mx, my + eye as f64, mz, 10.0, 30.0);
                }
                if self.sq_dist_to_id(e, m) > 2.25 {
                    if let Some((mx, _, mz, _, min_y, _)) = body {
                        self.nav_move_to_entity(e, l, nav, (mx, min_y, mz), 0.25, ax.safe_fall);
                    }
                } else if *breed_timer == 0 && matches!(self.entity_or_ghost(m), Some(Entity::PathMob(o)) if o.vil.mating) {
                    self.villager_breed(e, l, ax, m);
                }
                if l.random.next_int_bounded(35) == 0 {
                    self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 12 });
                }
            }
            Goal::FormCaravan { speed, target, countdown } => {
                *countdown -= 1;
                if let Some(t) = *target {
                    if self.sq_dist_to_id(e, t) > 4.0 {
                        let o = self.entity_or_ghost(t).expect("the entity").base();
                        let (tx, ty, tz) = (o.x, o.shape.min_y, o.z);
                        let s = *speed;
                        self.nav_move_to_entity(e, l, nav, (tx, ty, tz), s, ax.safe_fall);
                    }
                } else if nav.is_done() {
                    let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 16, 3, None, |_w, _x, _y, _z| 0.0f32) else { return };
                    let s = *speed;
                    self.nav_move_to(e, l, nav, x as f64, y as f64, z as f64, s, ax.safe_fall);
                }
            }
            Goal::LookAtEntity { target, look_time, .. } => {
                let t = target.expect("active with a target");
                let (x, y, z, eye, _, _) = self.target_body(t).expect("a looked-at entity is a living body");
                look.look_at(x, y + eye as f64, z, 10.0, ax.pitch_speed());
                *look_time -= 1;
            }
            Goal::FollowGolem { .. } | Goal::MoveTowardsTarget { .. } | Goal::IronGolemLook { .. } => self.golem_goal_tick(e, l, nav, look, goal, ax),
            Goal::VoxSchedule { .. } => self.vox_goal_tick(e, l, nav, look, goal, ax),
            Goal::StopFollowingCustomer | Goal::StayIndoors { .. } | Goal::WanderThroughVillage { .. } | Goal::WanderThroughVillageAtNight { .. } => {}
            other => unreachable!("{other:?} is not a villager goal"),
        }
    }

    /// `VillagerMatingGoal.breed`.
    pub(super) fn villager_breed(&mut self, e: &mut EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, mate: u64) {
        // makeChild: a new villager, initialize(null): the follow range bonus from its Random, a profession from
        // World.random
        let mut child = self.new_villager(0, 0.0, 0.0, 0.0);
        Self::mob_initialize(&mut child);
        child.vil.profession = self.random.next_int_bounded(5);
        // (the mate is not the entity ticking: its own state changes in the world)
        // (a mate whose object is no longer kept: nothing else sees the change)
        if let Some(Entity::PathMob(mut o)) = self.entity_or_ghost(mate).cloned() {
            {
                let PathMob { base, living, age, kind, .. } = &mut *o;
                let k = *kind;
                self.set_breeding_age(base, living, k, age, 6000);
            }
            // (a mate that left the world: the object the goal holds changes, nothing else sees it)
            if let Some(slot) = self.entity_or_ghost_mut(mate) {
                *slot = Entity::PathMob(o);
            }
        }
        let mut age = ax.age;
        self.set_breeding_age(e, l, MobKind::Villager, &mut age, 6000);
        ax.age = age;
        let baby_age = self.vox_baby_age();
        {
            let PathMob { base, living, age, kind, .. } = &mut child;
            let k = *kind;
            self.set_breeding_age(base, living, k, age, baby_age);
        }
        Self::set_position_and_angles(&mut child.base, &mut child.living, e.x, e.y, e.z, 0.0, 0.0);
        if let Some(id) = self.add_entity_id(Entity::PathMob(Box::new(child))) {
            let nid = self.entity_map[&id].base().network_id;
            self.entity_notify(EntityEvent::Status { entity: nid, status: 12 });
        }
    }

    // ---- the villager's AI tick

    /// `VillagerEntity.mobAiTick`: the village lookup every 70 + `nextInt(50)` ticks, then the level-up after a trade.
    pub(super) fn villager_ai_tick(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        if self.vox.is_some() {
            self.vox_villager_tick(e, l, ax);
        }
        let (fx, fy, fz) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
        ax.vil.divider -= 1;
        if ax.vil.divider <= 0 {
            self.villages.mark_for_update(fx, fy, fz);
            ax.vil.divider = 70 + l.random.next_int_bounded(50);
            ax.vil.village = self.villages.nearest_village(fx, fy, fz, 32);
            l.village = ax.vil.village;
            match ax.vil.village {
                None => ax.vil.home_radius = -1.0,
                Some(v) => {
                    let village = &self.villages.arena[v];
                    ax.vil.home = village.center;
                    ax.vil.home_radius = (village.radius as f32 * 0.6f32) as i32 as f32;
                    if ax.vil.converted_zombie {
                        ax.vil.converted_zombie = false;
                        self.villages.arena[v].update_all_reputations(5);
                    }
                }
            }
        }
        if ax.vil.customer.is_none() && ax.vil.level_up_countdown > 0 {
            ax.vil.level_up_countdown -= 1;
            if ax.vil.level_up_countdown <= 0 {
                if ax.vil.level_up {
                    if ax.vil.offers.as_ref().expect("offers exist after a trade").len() > 1 {
                        for o in ax.vil.offers.as_mut().expect("offers").iter_mut() {
                            if o.is_disabled() {
                                o.max_uses += l.random.next_int_bounded(6) + l.random.next_int_bounded(6) + 2;
                            }
                        }
                    }
                    self.villager_add_trade_offers(l, &mut ax.vil, 1);
                    ax.vil.level_up = false;
                    if let (Some(v), Some(name)) = (ax.vil.village, ax.vil.last_customer.clone()) {
                        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 14 });
                        self.villages.arena[v].update_reputation(&name, 1);
                    }
                }
                self.mob_add_effect(l, crate::entity::EffectInstance::new(10, 200, 0));
            }
        }
    }

    // ---- SavedVillageData

    /// `SavedVillageData.tick()` (after the chunk map in `ServerWorld.tick`).
    pub(super) fn villages_tick(&mut self) {
        self.villages.ticks += 1;
        let ticks = self.villages.ticks;
        let list = self.villages.list.clone();
        for v in list {
            self.village_tick(v, ticks);
        }
        // removeEmptyVillages
        let mut i = 0;
        while i < self.villages.list.len() {
            let v = self.villages.list[i];
            if self.villages.arena[v].doors.is_empty() {
                self.villages.list.remove(i);
                self.villages.dirty = true;
            } else {
                i += 1;
            }
        }
        // runPendingUpdate
        if !self.villages.pending_updates.is_empty() {
            let p = self.villages.pending_updates.remove(0);
            self.add_or_update_doors_around(p);
        }
        // addPendingDoors
        let pending = std::mem::take(&mut self.villages.pending_doors);
        for d in pending {
            let (dx, dy, dz) = {
                let door = &self.villages.doors[d];
                (door.x, door.y, door.z)
            };
            let mut joined = false;
            for k in 0..self.villages.list.len() {
                let v = self.villages.list[k];
                let village = &self.villages.arena[v];
                let dist = vec3i_squared_distance(village.center, dx, dy, dz) as i32;
                let r = 32 + village.radius;
                if dist <= r.wrapping_mul(r) {
                    self.villages.village_add_door(v, d);
                    joined = true;
                    break;
                }
            }
            if !joined {
                let v = self.villages.new_village();
                self.villages.village_add_door(v, d);
                self.villages.list.push(v);
                self.villages.dirty = true;
            }
        }
        if ticks % 400 == 0 {
            self.villages.dirty = true;
        }
    }

    /// `SavedVillageData.addOrUpdateDoorsAround(pos)`.
    fn add_or_update_doors_around(&mut self, pos: (i32, i32, i32)) {
        let ticks = self.villages.ticks;
        for x in pos.0 - 16..pos.0 + 16 {
            for y in pos.1 - 4..pos.1 + 4 {
                for z in pos.2 - 16..pos.2 + 16 {
                    if self.get_block(x, y, z) == 64 {
                        match self.villages.find_door(x, y, z) {
                            None => self.village_add_door_at(x, y, z),
                            Some(d) => self.villages.doors[d].last_update_tick = ticks,
                        }
                    }
                }
            }
        }
    }

    /// `SavedVillageData.addDoor(x, y, z)`: which side of the door is open to the sky decides the indoors side.
    fn village_add_door_at(&mut self, x: i32, y: i32, z: i32) {
        let facing = self.door_combined_metadata(x, y, z) & 3;
        let ticks = self.villages.ticks;
        if facing != 0 && facing != 2 {
            let mut n = 0;
            for dz in -5..0 {
                if self.has_sky_access(x, y, z + dz) {
                    n -= 1;
                }
            }
            for dz in 1..=5 {
                if self.has_sky_access(x, y, z + dz) {
                    n += 1;
                }
            }
            if n != 0 {
                let d = self.villages.new_door(VillageDoor::new(x, y, z, 0, if n > 0 { -2 } else { 2 }, ticks));
                self.villages.pending_doors.push(d);
            }
        } else {
            let mut n = 0;
            for dx in -5..0 {
                if self.has_sky_access(x + dx, y, z) {
                    n -= 1;
                }
            }
            for dx in 1..=5 {
                if self.has_sky_access(x + dx, y, z) {
                    n += 1;
                }
            }
            if n != 0 {
                let d = self.villages.new_door(VillageDoor::new(x, y, z, if n > 0 { -2 } else { 2 }, 0, ticks));
                self.villages.pending_doors.push(d);
            }
        }
    }

    /// `Village.tick(ticks)`.
    fn village_tick(&mut self, v: usize, ticks: i32) {
        self.villages.arena[v].ticks = ticks;
        self.village_remove_invalid_doors(v);
        // cleanUpAttackers
        let attackers = self.villages.arena[v].attackers.clone();
        let mut kept = Vec::new();
        for (id, last) in attackers {
            if self.entity_alive(id) && (ticks - last).abs() <= 300 {
                kept.push((id, last));
            }
        }
        self.villages.arena[v].attackers = kept;
        if ticks % 20 == 0 {
            // updatePopulationSize
            let (c, r) = (self.villages.arena[v].center, self.villages.arena[v].radius);
            let b = crate::entity::Aabb::new((c.0 - r) as f64, (c.1 - 4) as f64, (c.2 - r) as f64, (c.0 + r) as f64, (c.1 + 4) as f64, (c.2 + r) as f64);
            let n = self.entities_in_box_of(None, &b, section_class::MOB).into_iter().filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if m.kind == MobKind::Villager)).count();
            self.villages.arena[v].population_size = n as i32;
            if n == 0 {
                self.villages.arena[v].reputations.clear();
            }
        }
        if ticks % 30 == 0 {
            // updateIronGolemCount
            let (c, r) = (self.villages.arena[v].center, self.villages.arena[v].radius);
            let b = crate::entity::Aabb::new((c.0 - r) as f64, (c.1 - 4) as f64, (c.2 - r) as f64, (c.0 + r) as f64, (c.1 + 4) as f64, (c.2 + r) as f64);
            let n = self.entities_in_box_of(None, &b, section_class::MOB).into_iter().filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(m)) if m.kind == MobKind::IronGolem)).count();
            self.villages.arena[v].golems = n as i32;
        }
        let village = &self.villages.arena[v];
        let want = village.population_size / 10;
        // (VOX hostile village: no golem; the draw above stays, so the world Random runs as before)
        if village.golems < want && village.doors.len() > 20 && self.random.next_int_bounded(7000) == 0 && !village.vox_hostile {
            let c = self.villages.arena[v].center;
            if let Some((x, y, z)) = self.iron_golem_spawn_pos(v, floor_d(c.0 as f64), floor_d(c.1 as f64), floor_d(c.2 as f64), 2, 4, 2) {
                // new IronGolemEntity(world), setPosition, addEntity
                let g = self.new_iron_golem(x as f64, y as f64, z as f64);
                self.add_entity(Entity::PathMob(Box::new(g)));
                self.villages.arena[v].golems += 1;
            }
        }
    }

    /// `Village.removeInvalidDoors`: one `World.random` draw per tick, the doors that are gone or not seen for 1200 ticks
    /// dropped.
    fn village_remove_invalid_doors(&mut self, v: usize) {
        let mut changed = false;
        let reset = self.random.next_int_bounded(50) == 0;
        let ticks = self.villages.arena[v].ticks;
        let doors = self.villages.arena[v].doors.clone();
        let mut kept = Vec::new();
        for d in doors {
            if reset {
                self.villages.doors[d].restricted_ticks = 0;
            }
            let (x, y, z, last) = {
                let door = &self.villages.doors[d];
                (door.x, door.y, door.z, door.last_update_tick)
            };
            let id = self.get_block(x, y, z);
            let is_door = id > 0 && id == 64;
            if !is_door || (ticks - last).abs() > 1200 {
                let village = &mut self.villages.arena[v];
                village.combined.0 = village.combined.0.wrapping_sub(x);
                village.combined.1 = village.combined.1.wrapping_sub(y);
                village.combined.2 = village.combined.2.wrapping_sub(z);
                changed = true;
                self.villages.doors[d].is_outside_village = true;
            } else {
                kept.push(d);
            }
        }
        self.villages.arena[v].doors = kept;
        if changed {
            self.villages.update_center_and_radius(v);
        }
    }

    /// `Village.getSpawnPosForIronGolem`.
    fn iron_golem_spawn_pos(&mut self, v: usize, cx: i32, cy: i32, cz: i32, rx: i32, ry: i32, rz: i32) -> Option<(i32, i32, i32)> {
        for _ in 0..10 {
            let x = cx + self.random.next_int_bounded(16) - 8;
            let y = cy + self.random.next_int_bounded(6) - 3;
            let z = cz + self.random.next_int_bounded(16) - 8;
            if self.villages.arena[v].contains(x, y, z) && self.iron_golem_can_spawn(x, y, z, rx, ry, rz) {
                self.vec3_pool.create_n(1);
                return Some((x, y, z));
            }
        }
        None
    }

    /// `Village.canIronGolemSpawn`.
    fn iron_golem_can_spawn(&mut self, x: i32, y: i32, z: i32, rx: i32, ry: i32, rz: i32) -> bool {
        if !self.has_solid_top(x, y - 1, z) {
            return false;
        }
        let x0 = x - rx / 2;
        let z0 = z - rz / 2;
        for bx in x0..x0 + rx {
            for by in y..y + ry {
                for bz in z0..z0 + rz {
                    if self.is_solid_block(bx, by, bz) {
                        return false;
                    }
                }
            }
        }
        true
    }
}
