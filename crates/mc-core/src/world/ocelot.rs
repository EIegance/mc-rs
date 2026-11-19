//! Ocelots and cats (`OcelotEntity` over `TameableEntity`, D172), bug-for-bug: taming with raw fish (a third of the time),
//! the cat skins, sitting, the `OcelotSitOnBlockGoal` (chests, lit furnaces, beds), the attack goal, the sneaking and
//! sprinting that follow the movement speed, the ambient sounds, kittens at `initialize`, the chest an ocelot blocks, and
//! the jungle spawn rule.
//!
//! Not ported (panics): an ocelot hurting anything but a player or a chicken.

use super::mobs::{AnimalCtx, Attacker};
use super::*;
use crate::entity::{Aabb, Entity, EntityBase, Goal, LivingBase, MobKind, PathMob, PlayerEntity};
use crate::math_helper::floor_d;

/// `Item.FISH` (raw fish).
const FISH: i32 = 349;
/// `Block.CHEST`, `Block.LIT_FURNACE`, `Block.BED`.
const CHEST: i32 = 54;
const LIT_FURNACE: i32 = 62;
const BED: i32 = 26;
/// `LivingEntity.sprintingSpeedBoostModifier`'s UUID (662A6B8D-DA3E-4C1C-8813-96EA6097278D).
const SPRINT_ID: (i64, i64) = (0x662A_6B8D_DA3E_4C1C_u64 as i64, 0x8813_96EA_6097_278D_u64 as i64);

impl World {
    /// `OcelotEntity.mobAiTick()`: while the movement control moves, its speed picks the stance - 0.6 sneaking, 1.33 sprinting,
    /// anything else neither; standing still, neither.
    pub(super) fn ocelot_ai_tick(e: &mut EntityBase, l: &mut LivingBase, mv: &super::ai::MoveControl) {
        if mv.moving {
            let speed = mv.speed;
            if speed == 0.6 {
                e.sneaking = true;
                Self::mob_set_sprinting(e, l, false);
            } else if speed == 1.33 {
                e.sneaking = false;
                Self::mob_set_sprinting(e, l, true);
            } else {
                e.sneaking = false;
                Self::mob_set_sprinting(e, l, false);
            }
        } else {
            e.sneaking = false;
            Self::mob_set_sprinting(e, l, false);
        }
    }

    /// `LivingEntity.setSprinting(sprinting)` of a mob: flag 3, and the sprinting speed boost (0.3, multiply the total) removed
    /// if present, then added when sprinting (each change marks the attribute changed).
    pub(super) fn mob_set_sprinting(e: &mut EntityBase, l: &mut LivingBase, sprinting: bool) {
        e.sprinting = sprinting;
        if let Some(i) = l.speed_mods.iter().position(|m| m.id == SPRINT_ID) {
            l.speed_mods.remove(i);
            l.speed_dirty = true;
        }
        if sprinting {
            l.speed_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Sprinting speed boost"), amount: 0.3f32 as f64, operation: 2, id: SPRINT_ID });
            l.speed_dirty = true;
        }
    }

    /// `OcelotEntity.getAmbientSound()`: a tamed ocelot purrs in love, else meows (a fourth of the time a longer one); an untamed one
    /// makes the empty sound. The roll is drawn from the ocelot's Random.
    pub(super) fn ocelot_ambient_sound(c: &PathMob) -> &'static str {
        if c.tame.tamed {
            if c.in_love > 0 {
                "mob.cat.purr"
            } else if c.living.random.next_int_bounded(4) == 0 {
                "mob.cat.purreow"
            } else {
                "mob.cat.meow"
            }
        } else {
            ""
        }
    }

    /// `TameableEntity.addTamingParticles(success)`: 7 particles; the server only draws their arguments (three Gaussians, then three
    /// floats each).
    pub(super) fn tame_particles(l: &LivingBase) {
        let r = &l.random;
        for _ in 0..7 {
            r.next_gaussian();
            r.next_gaussian();
            r.next_gaussian();
            r.next_float();
            r.next_float();
            r.next_float();
        }
    }

    /// `OcelotEntity.interactMob(player)` before `AnimalEntity.interactMob`: an owner's click (not with fish) toggles the sit goal;
    /// raw fish held out to an untamed ocelot that is tempted (within 3 blocks) is used up and tames it a third of the time (a
    /// random skin, the owner, sitting); true when the fish was used.
    pub(super) fn ocelot_interact(&mut self, p: &mut PlayerEntity, target: u64, held: Option<i32>, sel: usize) -> bool {
        let creative = p.abilities.creative_mode;
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { return false };
        if m.tame.tamed {
            if p.name.eq_ignore_ascii_case(&m.tame.owner) && held != Some(FISH) {
                m.living.sit_enabled = !m.tame.sitting;
            }
            return false;
        }
        let tempted = m.goals.goals.iter().any(|(_, g)| matches!(g, Goal::Tempt { active: true, .. }));
        let (dx, dy, dz) = (p.base.x - m.base.x, p.base.y - m.base.y, p.base.z - m.base.z);
        if tempted && held == Some(FISH) && dx * dx + dy * dy + dz * dz < 9.0 {
            if !creative {
                p.inventory.items[sel].as_mut().expect("held").size -= 1;
            }
            if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                p.inventory.items[sel] = None;
            }
            let nid = m.base.network_id;
            if m.living.random.next_int_bounded(3) == 0 {
                m.tame.set_tamed(true);
                m.tame.variant = 1 + self.random.next_int_bounded(3);
                m.tame.owner = p.name.clone();
                Self::tame_particles(&m.living);
                m.living.sit_enabled = true;
                self.entity_notify(EntityEvent::Status { entity: nid, status: 7 });
            } else {
                Self::tame_particles(&m.living);
                self.entity_notify(EntityEvent::Status { entity: nid, status: 6 });
            }
            return true;
        }
        false
    }

    /// `OcelotEntity.tryDamage(target)`: `target.takeDamage(DamageSource.mob(this), 3.0F)`.
    pub(super) fn ocelot_try_damage(&mut self, e: &EntityBase, target: u64) -> bool {
        const AMOUNT: f32 = 3.0f32;
        match self.entity_map.get(&target) {
            Some(Entity::Player(pl)) => {
                let mut p = pl.clone();
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Mob { id: e.id, x: e.x, z: e.z }, AMOUNT);
                self.entity_map.insert(target, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(m)) => {
                // (NP3, D: an ocelot's only target goal is `UntamedActiveTargetGoal(ChickenEntity.class)`, and nothing else sets its target)
                assert!(m.kind == MobKind::Chicken, "an ocelot hurting a {:?} is not ported", m.kind);
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&target) else { unreachable!() };
                // AnimalEntity.takeDamage: the flee cooldown, out of love
                m.fast_movement_cooldown = 60;
                m.in_love = 0;
                let attacker = Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true, looting: 0 };
                let hit = Self::living_take_damage_from(self, &mut m.base, &mut m.living, AMOUNT, false, false, None, Some(attacker));
                self.entity_map.insert(target, Entity::PathMob(m));
                hit
            }
            // (NP3, D: as above, the target is a chicken)
            other => panic!("an ocelot hurting {other:?} is not ported"),
        }
    }

    /// `OcelotEntity.initialize(data)` after `MobEntity.initialize`: one time in seven two kittens (age -24000) appear at the ocelot.
    pub(super) fn ocelot_initialize(&mut self, m: &mut PathMob) {
        Self::mob_initialize(m);
        if self.random.next_int_bounded(7) == 0 {
            // an ocelot that is not added yet (a spawn egg's, a spawner's: `initialize` runs before `addEntity`) already took its constructor's
            // network id and entity Random seed (vanilla: `new OcelotEntity` first): both are reserved now, so the kittens' come after
            // them, and the ocelot's add takes its id back (`World::add_entity_id`)
            let reserved = if m.base.id == 0 {
                self.entity_randoms += 1;
                let nid = self.next_network_id;
                self.next_network_id += 1;
                Some(nid)
            } else {
                None
            };
            for _ in 0..2 {
                let mut kitten = self.new_animal(MobKind::Ocelot, 0.0, 0.0, 0.0);
                Self::set_position_and_angles(&mut kitten.base, &mut kitten.living, m.base.x, m.base.y, m.base.z, m.base.yaw, 0.0);
                let PathMob { base, living, age, kind, .. } = &mut kitten;
                let k = *kind;
                self.set_breeding_age(base, living, k, age, -24000);
                self.add_entity(Entity::PathMob(Box::new(kitten)));
            }
            self.ocelot_pending = reserved;
        }
    }

    /// `OcelotEntity.canSpawn()`: a third of the time no (`World.random`); free space at least at sea level on grass or leaves.
    pub(super) fn ocelot_can_spawn(&mut self, b: &EntityBase) -> bool {
        if self.random.next_int_bounded(3) == 0 {
            return false;
        }
        if self.is_unobstructed_pub(&b.shape) && self.get_collisions(&b.shape).is_empty() && !self.contains_liquid_pub(&b.shape) {
            let (x, y, z) = (floor_d(b.x), floor_d(b.shape.min_y), floor_d(b.z));
            if y < 63 {
                return false;
            }
            let below = self.get_block(x, y - 1, z);
            if below == 2 || below == 18 {
                return true;
            }
        }
        false
    }

    /// `ChestBlock.isLockedByOcelot(world, x, y, z)`: an ocelot sitting in the cell above the chest.
    pub(super) fn locked_by_ocelot(&mut self, x: i32, y: i32, z: i32) -> bool {
        let b = Aabb::new(x as f64, (y + 1) as f64, z as f64, (x + 1) as f64, (y + 2) as f64, (z + 1) as f64);
        self.entities_in_box_of(None, &b, section_class::MOB).into_iter().any(|id| matches!(self.entity_map.get(&id), Some(Entity::PathMob(m)) if m.kind == MobKind::Ocelot && m.tame.sitting))
    }

    /// `OcelotSitOnBlockGoal.canSitOnBlock(world, x, y, z)`: a chest nobody has open, a lit furnace, the foot of a bed.
    fn ocelot_can_sit_on(&mut self, x: i32, y: i32, z: i32) -> bool {
        let id = self.get_block(x, y, z);
        let meta = self.get_block_metadata(x, y, z);
        if id == CHEST {
            match self.get_block_entity(x, y, z) {
                Some(crate::block_entity::BlockEntity::Chest(c)) => {
                    if c.viewers < 1 {
                        return true;
                    }
                }
                other => panic!("NullPointerException / ClassCastException: not a chest ({other:?})"),
            }
        } else {
            if id == LIT_FURNACE {
                return true;
            }
            if id == BED && meta & 8 == 0 {
                return true;
            }
        }
        false
    }

    /// `OcelotSitOnBlockGoal.isNearValidBlock()`: the closest cell of the ocelot's row within 8 blocks where it can sit, with air
    /// above; the goal's target is kept.
    fn ocelot_near_valid_block(&mut self, e: &EntityBase, target: &mut (i32, i32, i32)) -> bool {
        let y = self.path_trunc(e.y);
        let mut best = 2.147483647E9f64;
        let mut x = e.x as i32 - 8;
        while (x as f64) < e.x + 8.0 {
            let mut z = e.z as i32 - 8;
            while (z as f64) < e.z + 8.0 {
                if self.ocelot_can_sit_on(x, y, z) && self.get_block(x, y + 1, z) == 0 {
                    let (dx, dy, dz) = (e.x - x as f64, e.y - y as f64, e.z - z as f64);
                    let d = dx * dx + dy * dy + dz * dz;
                    if d < best {
                        *target = (x, y, z);
                        best = d;
                    }
                }
                z += 1;
            }
            x += 1;
        }
        best < 2.147483647E9f64
    }

    pub(super) fn ocelot_goal_can_start(&mut self, e: &mut EntityBase, goal: &mut Goal, l: &LivingBase, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::OcelotSitOnBlock { target, .. } => {
                ax.tame.tamed && !ax.tame.sitting && l.random.next_double() <= 0.0065f32 as f64 && self.ocelot_near_valid_block(e, target)
            }
            // AttackGoal.canStart: the attack target is taken
            Goal::CatAttack { target, .. } => match ax.attack_target {
                Some(t) => {
                    *target = Some(t);
                    true
                }
                None => false,
            },
            other => unreachable!("{other:?}"),
        }
    }

    pub(super) fn ocelot_goal_should_continue(&mut self, e: &mut EntityBase, goal: &mut Goal, nav: &super::ai::Navigation, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::OcelotSitOnBlock { timer, sitting_timer, max_stay_time, target, .. } => {
                let (x, y, z) = *target;
                *timer <= *max_stay_time && *sitting_timer <= 60 && self.ocelot_can_sit_on(x, y, z)
            }
            Goal::CatAttack { target, .. } => {
                let t = target.expect("started with a target");
                if !self.entity_alive(t) {
                    return false;
                }
                let (tx, ty, tz, ..) = self.target_body(t).expect("an alive target has a body");
                let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
                if dx * dx + dy * dy + dz * dz > 225.0 {
                    return false;
                }
                !nav.is_done() || ax.attack_target.is_some_and(|a| {
                    *target = Some(a);
                    true
                })
            }
            other => unreachable!("{other:?}"),
        }
    }

    pub(super) fn ocelot_goal_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut super::ai::Navigation, goal: &mut Goal, ax: &AnimalCtx) {
        if let Goal::OcelotSitOnBlock { speed, timer, sitting_timer, max_stay_time, target } = goal {
            let (x, y, z) = *target;
            let s = *speed;
            self.nav_move_to(e, l, nav, x as f64 + 0.5, (y + 1) as f64, z as f64 + 0.5, s, ax.safe_fall);
            *timer = 0;
            *sitting_timer = 0;
            let inner = l.random.next_int_bounded(1200) + 1200;
            *max_stay_time = l.random.next_int_bounded(inner) + 1200;
            l.sit_enabled = false;
        }
    }

    pub(super) fn ocelot_goal_stop(goal: &mut Goal, nav: &mut super::ai::Navigation, ax: &mut AnimalCtx) {
        match goal {
            Goal::OcelotSitOnBlock { .. } => ax.tame.set_sitting(false),
            Goal::CatAttack { target, .. } => {
                *target = None;
                nav.path = None;
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_arguments, clippy::neg_cmp_op_on_partial_ord)]
    pub(super) fn ocelot_goal_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut super::ai::Navigation, look: &mut super::ai::LookControl, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::OcelotSitOnBlock { speed, timer, sitting_timer, target, .. } => {
                *timer += 1;
                l.sit_enabled = false;
                let (x, y, z) = *target;
                let (dx, dy, dz) = (e.x - x as f64, e.y - (y + 1) as f64, e.z - z as f64);
                if dx * dx + dy * dy + dz * dz > 1.0 {
                    ax.tame.set_sitting(false);
                    let s = *speed;
                    self.nav_move_to(e, l, nav, x as f64 + 0.5, (y + 1) as f64, z as f64 + 0.5, s, ax.safe_fall);
                    *sitting_timer += 1;
                } else if !ax.tame.sitting {
                    ax.tame.set_sitting(true);
                } else {
                    *sitting_timer -= 1;
                }
            }
            Goal::CatAttack { target, cooldown } => {
                let t = target.expect("active with a target");
                let (tx, ty, tz, eye, min_y, _) = self.target_body(t).expect("an alive target has a body");
                look.look_at(tx, ty + eye as f64, tz, 30.0, 30.0);
                let width2 = (e.width * 2.0f32 * (e.width * 2.0f32)) as f64;
                let (dx, dy, dz) = (e.x - tx, e.y - min_y, e.z - tz);
                let d = dx * dx + dy * dy + dz * dz;
                let mut speed = 0.8;
                if d > width2 && d < 16.0 {
                    speed = 1.33;
                } else if d < 225.0 {
                    speed = 0.6;
                }
                self.nav_move_to_entity(e, l, nav, (tx, min_y, tz), speed, ax.safe_fall);
                *cooldown = (*cooldown - 1).max(0);
                if !(d > width2) && *cooldown <= 0 {
                    *cooldown = 20;
                    self.ocelot_try_damage(e, t);
                }
            }
            _ => {}
        }
    }
}
