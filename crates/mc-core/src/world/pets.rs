//! Wolves (`WolfEntity` over `TameableEntity`), bug-for-bug: the ambient sound, the shaking after getting wet, the
//! owner lookup, the sit / pounce / follow-owner / beg goals, a wolf's bite, and what a wolf may attack
//! (`WolfEntity.shouldAttack`).
//!
//! Not ported (panics): a wolf biting something but a player or a passive animal, two players fighting (the owner
//! attacking another player), the leash.

use super::mobs::{AnimalCtx, Attacker};
use super::*;
use crate::entity::{Entity, EntityBase, Goal, LivingBase, MobBase, MobKind, TameState};
use crate::math_helper::{floor_d, sqrt_d};

/// `Item.BY_ID[id] instanceof FoodItem && canBeCooked()` -> its hunger points: the meats a wolf eats.
pub(crate) fn wolf_food_points(id: i32) -> Option<i32> {
    match id {
        319 => Some(3),
        320 => Some(8),
        363 => Some(3),
        364 => Some(8),
        365 => Some(2),
        366 => Some(6),
        367 => Some(4),
        _ => None,
    }
}

impl World {
    /// `World.getPlayer(name)`: the first player whose name equals it.
    pub(super) fn player_by_name(&self, name: &str) -> Option<u64> {
        for &id in &self.player_ids {
            if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
                if p.name == name {
                    return Some(id);
                }
            }
        }
        None
    }

    /// `TameableEntity.getOwner()`.
    pub(super) fn tame_owner(&self, t: &TameState) -> Option<u64> {
        self.player_by_name(&t.owner)
    }

    /// `WolfEntity.getAmbientSound()` (the Random is the wolf's own).
    pub(super) fn wolf_ambient_sound(t: &TameState, l: &LivingBase) -> &'static str {
        if t.angry {
            "mob.wolf.growl"
        } else if l.random.next_int_bounded(3) == 0 {
            if t.tamed && t.health_data < 10.0f32 {
                "mob.wolf.whine"
            } else {
                "mob.wolf.panting"
            }
        } else {
            "mob.wolf.bark"
        }
    }

    /// `WolfEntity.tick` after `super.tick()`: the begging head roll, then wet / shaking.
    pub(super) fn wolf_tick_tail(&mut self, e: &mut EntityBase, l: &mut LivingBase, t: &mut TameState) {
        t.last_head_roll = t.head_roll;
        if t.begging {
            t.head_roll += (1.0f32 - t.head_roll) * 0.4f32;
        } else {
            t.head_roll += (0.0f32 - t.head_roll) * 0.4f32;
        }
        // (isBegging: lookTimer = 10 - the old AI's look timer, unused here)
        let in_water_or_rain = l.in_water || self.is_raining_at(floor_d(e.x), floor_d(e.y), floor_d(e.z)) || self.is_raining_at(floor_d(e.x), floor_d(e.y + e.height as f64), floor_d(e.z));
        if in_water_or_rain {
            t.wet = true;
            t.shaking = false;
            t.shake_progress = 0.0;
            t.last_shake_progress = 0.0;
        } else if (t.wet || t.shaking) && t.shaking {
            if t.shake_progress == 0.0 {
                let pitch = (l.random.next_float() - l.random.next_float()) * 0.2f32 + 1.0f32;
                self.living_sound(e, "mob.wolf.shake", 0.4f32, pitch);
            }
            t.last_shake_progress = t.shake_progress;
            t.shake_progress += 0.05f32;
            if t.last_shake_progress >= 2.0f32 {
                t.wet = false;
                t.shaking = false;
                t.last_shake_progress = 0.0;
                t.shake_progress = 0.0;
            }
            if t.shake_progress > 0.4f32 {
                let n = (crate::math_helper::sin((t.shake_progress - 0.4f32) * std::f32::consts::PI) * 7.0f32) as i32;
                let y = e.shape.min_y as f32 + 0.8f32;
                for _ in 0..n {
                    // the splash particle's offsets (a server only draws them)
                    let dx = (l.random.next_float() * 2.0f32 - 1.0f32) * e.width * 0.5f32;
                    let dz = (l.random.next_float() * 2.0f32 - 1.0f32) * e.width * 0.5f32;
                    if self.remote_mob_move {
                        self.remote_particles.push(super::client_ticks::ClientParticle {
                            name: "splash".into(),
                            pos: (e.x + dx as f64, y as f64, e.z + dz as f64),
                            vel: (e.velocity_x, e.velocity_y, e.velocity_z),
                        });
                    }
                }
            }
        }
    }

    /// `WolfEntity.setAttackTarget(target)`: the angry flag follows the target.
    pub(super) fn wolf_set_attack_target(m: &mut MobBase, t: &mut TameState, wolf: bool, target: Option<u64>) {
        m.attack_target = target;
        if wolf {
            match target {
                None => t.set_angry(false),
                Some(_) => {
                    if !t.tamed {
                        t.set_angry(true);
                    }
                }
            }
        }
    }

    /// `WolfEntity.shouldAttack(target, attacker)` for the owner as the attacker.
    pub(super) fn wolf_should_attack(&mut self, target: u64, owner: u64) -> bool {
        match self.entity_map.get(&target) {
            Some(Entity::PathMob(m)) if m.kind == MobKind::Creeper => false,
            Some(Entity::PathMob(m)) if m.kind == MobKind::Wolf => !(m.tame.tamed && self.tame_owner(&m.tame) == Some(owner)),
            Some(Entity::PathMob(m)) if m.kind == MobKind::Horse => panic!("a wolf attacking a horse ({:?}) is not ported", m.base.id),
            Some(Entity::Player(t)) => {
                // the owner is a player: `attacker.canAttack(target)` (the pvp setting; the owner's team and friendly fire), and the
                // target is no tame horse
                let target_name = t.name.clone();
                match self.entity_map.get(&owner) {
                    Some(Entity::Player(o)) => {
                        let owner_name = o.name.clone();
                        self.player_can_attack(&owner_name, &target_name)
                    }
                    _ => panic!("a wolf whose owner is out of the entity map taking its side in a fight between players is not ported"),
                }
            }
            _ => true,
        }
    }

    /// `WolfEntity.tryDamage(target)`: `target.takeDamage(DamageSource.mob(this), tamed ? 4 : 2)`.
    pub(super) fn wolf_try_damage(&mut self, e: &EntityBase, t: &TameState, target: u64) -> bool {
        let amount = if t.tamed { 4.0f32 } else { 2.0f32 };
        match self.entity_map.get(&target) {
            Some(Entity::Player(pl)) => {
                let mut p = pl.clone();
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Mob { id: e.id, x: e.x, z: e.z }, amount);
                self.entity_map.insert(target, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(m)) => {
                assert!(
                    matches!(m.kind, MobKind::Sheep | MobKind::Pig | MobKind::Cow | MobKind::MushroomCow | MobKind::Chicken | MobKind::Wolf),
                    "a wolf biting a {:?} is not ported",
                    m.kind
                );
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&target) else { unreachable!() };
                // AnimalEntity.takeDamage: the flee cooldown, no walk target, out of love
                m.fast_movement_cooldown = 60;
                m.in_love = 0;
                let attacker = Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true };
                let hit = Self::living_take_damage_from(self, &mut m.base, &mut m.living, amount, false, false, None, Some(attacker));
                self.entity_map.insert(target, Entity::PathMob(m));
                hit
            }
            other => panic!("a wolf biting {other:?} is not ported"),
        }
    }

    /// `MooshroomEntity.interactMob` for a mooshroom that is not a baby: a bowl becomes stew, shears turn it into a cow
    /// with five red mushrooms. True when it consumed the click.
    pub(super) fn mooshroom_interact(&mut self, p: &mut crate::entity::PlayerEntity, target: u64, held: Option<i32>, sel: usize) -> bool {
        let creative = p.abilities.creative_mode;
        let Some(Entity::PathMob(m)) = self.entity_map.get(&target) else { return false };
        if m.age < 0 {
            return false;
        }
        if held == Some(281) {
            if p.inventory.items[sel].as_ref().expect("held").size == 1 {
                p.inventory.items[sel] = Some(crate::item::ItemStack::new(282, 1, 0));
                return true;
            }
            let mut stew = crate::item::ItemStack::new(282, 1, 0);
            if p.inventory.add_item(&mut stew, creative) && !creative {
                // removeItem(selectedSlot, 1)
                let st = p.inventory.items[sel].as_mut().expect("held");
                st.size -= 1;
                if st.size <= 0 {
                    p.inventory.items[sel] = None;
                }
                return true;
            }
        }
        if held == Some(359) {
            let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { unreachable!() };
            // remove(); the largeexplode particle is the client's
            m.base.removed = true;
            let (x, y, z, yaw, pitch, health, body_yaw, height) = (m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.pitch, m.living.health, m.living.body_yaw, m.base.height);
            let mut cow = self.new_animal(MobKind::Cow, 0.0, 0.0, 0.0);
            Self::set_position_and_angles(&mut cow.base, &mut cow.living, x, y, z, yaw, pitch);
            cow.living.health = health.clamp(0.0, cow.living.max_health);
            cow.living.body_yaw = body_yaw;
            self.add_entity(Entity::PathMob(cow));
            for _ in 0..5 {
                let item = crate::entity::ItemEntity::new(x, y + height as f64, z, crate::item::ItemStack::new(40, 1, 0));
                self.add_entity(Entity::Item(item));
            }
            return true;
        }
        false
    }

    /// `WolfEntity.interactMob`: a tamed wolf eats meat (healing), takes a collar dye and sits / stands for its owner;
    /// an untamed, not angry wolf is tamed with a bone (a third of the time). True when it consumed the click (the rest
    /// falls to `AnimalEntity.interactMob`).
    pub(super) fn wolf_interact(&mut self, p: &mut crate::entity::PlayerEntity, target: u64, held: Option<i32>, sel: usize) -> bool {
        let creative = p.abilities.creative_mode;
        let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&target) else { return false };
        if m.tame.tamed {
            if let Some(id) = held {
                if let Some(points) = wolf_food_points(id) {
                    if m.tame.health_data < 20.0f32 {
                        if !creative {
                            p.inventory.items[sel].as_mut().expect("held").size -= 1;
                        }
                        // heal(points): setHealth(health + points) when alive
                        if m.living.health > 0.0 {
                            m.living.health = (m.living.health + points as f32).clamp(0.0, m.living.max_health);
                        }
                        if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                            p.inventory.items[sel] = None;
                        }
                        return true;
                    }
                } else if id == 351 {
                    let meta = p.inventory.items[sel].as_ref().expect("held").metadata;
                    // ColoredBlock.getBlockMetadataForItemMetadata
                    let color = !meta & 15;
                    if color != m.tame.collar {
                        m.tame.collar = color;
                        if !creative {
                            let st = p.inventory.items[sel].as_mut().expect("held");
                            st.size -= 1;
                            if st.size <= 0 {
                                p.inventory.items[sel] = None;
                            }
                        }
                        return true;
                    }
                }
            }
            let breeding = held.is_some_and(|id| wolf_food_points(id).is_some());
            if p.name.eq_ignore_ascii_case(&m.tame.owner) && !breeding {
                m.living.sit_enabled = !m.tame.sitting;
                m.living.jumping = false;
                m.mob.jump_active = false;
                m.old_path = None;
                m.mob.walk_target = None;
                Self::wolf_set_attack_target(&mut m.mob, &mut m.tame, true, None);
            }
            return false;
        }
        if held == Some(352) && !m.tame.angry {
            if !creative {
                p.inventory.items[sel].as_mut().expect("held").size -= 1;
            }
            if p.inventory.items[sel].as_ref().is_some_and(|s| s.size <= 0) {
                p.inventory.items[sel] = None;
            }
            let nid = m.base.network_id;
            let tamed = m.living.random.next_int_bounded(3) == 0;
            if tamed {
                // setTamed(true): the maximum health 20
                m.tame.set_tamed(true);
                m.living.max_health = 20.0;
                m.living.max_health_dirty = true;
                m.old_path = None;
                Self::wolf_set_attack_target(&mut m.mob, &mut m.tame, true, None);
                m.living.sit_enabled = true;
                m.living.health = 20.0f32.clamp(0.0, m.living.max_health);
                m.tame.owner = p.name.clone();
            }
            // addTamingParticles: 7 x (3 gaussians, 3 floats)
            for _ in 0..7 {
                let r = &m.living.random;
                r.next_gaussian();
                r.next_gaussian();
                r.next_gaussian();
                r.next_float();
                r.next_float();
                r.next_float();
            }
            self.entity_notify(EntityEvent::Status { entity: nid, status: if tamed { 7 } else { 6 } });
            return true;
        }
        false
    }

    // ---- goals

    /// `squaredDistanceTo(other)` between the goal's mob and another living entity.
    pub(super) fn dist2_to(&self, e: &EntityBase, other: u64) -> f64 {
        let (tx, ty, tz, ..) = self.target_body(other).expect("the entity a pet goal follows was never in the world");
        let (dx, dy, dz) = (e.x - tx, e.y - ty, e.z - tz);
        dx * dx + dy * dy + dz * dz
    }

    /// `SitGoal.canStart()`.
    fn sit_can_start(&mut self, e: &EntityBase, l: &LivingBase, t: &TameState) -> bool {
        if !t.tamed {
            return false;
        }
        if l.in_water {
            return false;
        }
        if !e.on_ground {
            return false;
        }
        match self.tame_owner(t) {
            None => true,
            Some(o) => {
                let owner_attacked = matches!(self.entity_map.get(&o), Some(Entity::Player(p)) if p.living.attacker.is_some());
                if self.dist2_to(e, o) < 144.0 && owner_attacked {
                    false
                } else {
                    l.sit_enabled
                }
            }
        }
    }

    /// `WolfBegGoal.isAttractive(player)`.
    fn beg_attractive(&self, player: u64, t: &TameState) -> bool {
        let Some(Entity::Player(p)) = self.entity_map.get(&player) else { return false };
        let Some(s) = p.equipment(0) else { return false };
        if !t.tamed && s.id == 352 {
            return true;
        }
        wolf_food_points(s.id).is_some()
    }

    pub(super) fn pets_goal_can_start(&mut self, e: &mut EntityBase, l: &LivingBase, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::Sit => self.sit_can_start(e, l, &ax.tame),
            Goal::Pounce { target, .. } => {
                *target = ax.attack_target;
                let Some(t) = *target else { return false };
                let d = self.dist2_to(e, t);
                if d < 4.0 || d > 16.0 {
                    return false;
                }
                if !e.on_ground {
                    return false;
                }
                l.random.next_int_bounded(5) == 0
            }
            Goal::FollowOwner { min_distance, owner, .. } => {
                let Some(o) = self.tame_owner(&ax.tame) else { return false };
                if ax.tame.sitting {
                    return false;
                }
                if self.dist2_to(e, o) < (*min_distance * *min_distance) as f64 {
                    return false;
                }
                *owner = Some(o);
                true
            }
            Goal::WolfBeg { distance, player, .. } => {
                *player = self.nearest_player(e.x, e.y, e.z, *distance as f64);
                match *player {
                    None => false,
                    Some(p) => self.beg_attractive(p, &ax.tame),
                }
            }
            other => unreachable!("{other:?}"),
        }
    }

    pub(super) fn pets_goal_should_continue(&mut self, e: &mut EntityBase, l: &LivingBase, nav: &super::ai::Navigation, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::Sit => self.sit_can_start(e, l, &ax.tame),
            Goal::Pounce { .. } => !e.on_ground,
            Goal::FollowOwner { max_distance, owner, .. } => {
                let o = owner.expect("started with an owner");
                !nav.is_done() && self.dist2_to(e, o) > (*max_distance * *max_distance) as f64 && !ax.tame.sitting
            }
            Goal::WolfBeg { distance, player, timer } => {
                let p = player.expect("started with a player");
                if self.living_player(p).is_none() {
                    return false;
                }
                if self.dist2_to(e, p) > (*distance * *distance) as f64 {
                    return false;
                }
                *timer > 0 && self.beg_attractive(p, &ax.tame)
            }
            other => unreachable!("{other:?}"),
        }
    }

    pub(super) fn pets_goal_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut super::ai::Navigation, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::Sit => {
                nav.path = None;
                ax.tame.set_sitting(true);
            }
            Goal::Pounce { speed, target } => {
                let t = target.expect("started with a target");
                let (tx, _, tz, ..) = self.target_body(t).expect("a pounce target");
                let dx = tx - e.x;
                let dz = tz - e.z;
                let f = sqrt_d(dx * dx + dz * dz);
                e.velocity_x += dx / f as f64 * 0.5 * 0.8f32 as f64 + e.velocity_x * 0.2f32 as f64;
                e.velocity_z += dz / f as f64 * 0.5 * 0.8f32 as f64 + e.velocity_z * 0.2f32 as f64;
                e.velocity_y = *speed as f64;
            }
            Goal::FollowOwner { update_timer, in_water, .. } => {
                *update_timer = 0;
                *in_water = nav.can_float;
                nav.can_float = false;
            }
            Goal::WolfBeg { timer, .. } => {
                ax.tame.set_begging(true);
                *timer = 40 + l.random.next_int_bounded(40);
            }
            other => unreachable!("{other:?}"),
        }
    }

    pub(super) fn pets_goal_stop(goal: &mut Goal, nav: &mut super::ai::Navigation, ax: &mut AnimalCtx) {
        match goal {
            Goal::Sit => ax.tame.set_sitting(false),
            Goal::FollowOwner { owner, in_water, .. } => {
                *owner = None;
                nav.path = None;
                nav.can_float = *in_water;
            }
            Goal::WolfBeg { player, .. } => {
                ax.tame.set_begging(false);
                *player = None;
            }
            _ => {}
        }
    }

    /// `FollowOwnerGoal.tick` / `WolfBegGoal.tick`.
    pub(super) fn pets_goal_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut super::ai::Navigation, look: &mut super::ai::LookControl, goal: &mut Goal, ax: &AnimalCtx) {
        match goal {
            Goal::FollowOwner { speed, owner, update_timer, .. } => {
                let o = owner.expect("active with an owner");
                let (ox, oy, oz, eye, min_y, _) = self.target_body(o).expect("an owner that was never in the world");
                look.look_at(ox, oy + eye as f64, oz, 10.0, ax.pitch_speed());
                if !ax.tame.sitting {
                    *update_timer -= 1;
                    if *update_timer <= 0 {
                        *update_timer = 10;
                        let s = *speed;
                        if !self.nav_move_to_entity(e, l, nav, (ox, min_y, oz), s, ax.safe_fall) && !l.leashed && self.dist2_to(e, o) >= 144.0 {
                            let x0 = floor_d(ox) - 2;
                            let z0 = floor_d(oz) - 2;
                            let y0 = floor_d(min_y);
                            for dx in 0..=4 {
                                for dz in 0..=4 {
                                    if (dx < 1 || dz < 1 || dx > 3 || dz > 3)
                                        && self.has_solid_top(x0 + dx, y0 - 1, z0 + dz)
                                        && !self.is_solid_block(x0 + dx, y0, z0 + dz)
                                        && !self.is_solid_block(x0 + dx, y0 + 1, z0 + dz)
                                    {
                                        let (yaw, pitch) = (e.yaw, l.pitch);
                                        Self::set_position_and_angles(e, l, (x0 + dx) as f32 as f64 + 0.5f32 as f64, y0 as f64, (z0 + dz) as f32 as f64 + 0.5f32 as f64, yaw, pitch);
                                        nav.path = None;
                                        return;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            Goal::WolfBeg { player, timer, .. } => {
                let p = player.expect("active with a player");
                let (px, py, pz, _) = self.player_state(p);
                look.look_at(px, py + 1.62f32 as f64, pz, 10.0, ax.pitch_speed());
                *timer -= 1;
            }
            _ => {}
        }
    }
}
