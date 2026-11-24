//! Iron golems, snow golems and what a village does with them (D157), bug-for-bug: `IronGolemEntity` (the village lookup
//! of `mobAiTick`, `mobTick`'s dust, `pushAway`, the throwing attack, drops, `die`), its goals (`GoToEntityTargetGoal`,
//! `IronGolemLookGoal`, a baby villager's `FollowGolemGoal`), the village's attackers and reputations
//! (`VillagerEntity.setAttacker` and `die`, `Village.getNearestAttacker` / `getNearestPlayer`), mobs hurting mobs
//! (`mob_deal_damage`), `SnowGolemEntity.mobTick` (rain and heat hurt it, it leaves snow).

// `!(a > b)` as vanilla writes it (floats)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use super::ai::{LookControl, Navigation};
use super::mobs::{AnimalCtx, Attacker};
use super::targets::is_monster_kind;
use super::*;
use crate::entity::{Entity, EntityBase, Goal, LivingBase, LookClass, MobKind, PathMob};
use crate::math_helper::floor_d;

/// `Entity.squaredDistanceTo(x, y, z)`.
fn dist_sq(e: &EntityBase, x: f64, y: f64, z: f64) -> f64 {
    let (dx, dy, dz) = (e.x - x, e.y - y, e.z - z);
    dx * dx + dy * dy + dz * dz
}

impl World {
    /// `new IronGolemEntity(world)` at a position (`setPosition`).
    pub fn new_iron_golem(&mut self, x: f64, y: f64, z: f64) -> PathMob {
        self.new_animal(MobKind::IronGolem, x, y, z)
    }

    /// `new SnowGolemEntity(world)` at a position.
    pub fn new_snow_golem(&mut self, x: f64, y: f64, z: f64) -> PathMob {
        self.new_animal(MobKind::SnowGolem, x, y, z)
    }

    // ---- the village's attackers and reputations

    /// `PlayerEntity.getCommandSourceName()` of a player (by entity id; the player may be out of the map while its packet
    /// is handled: the names are kept every tick).
    pub(super) fn player_name_of(&self, id: u64) -> String {
        if let Some(Entity::Player(p)) = self.entity_map.get(&id) {
            return p.name.clone();
        }
        self.player_names.get(&id).cloned().unwrap_or_else(|| panic!("the name of player {id} is not known"))
    }

    /// `Village.addOrUpdateAttacker(attacker)`.
    pub(super) fn village_add_or_update_attacker(&mut self, v: usize, attacker: u64) {
        let village = &mut self.villages.arena[v];
        let ticks = village.ticks;
        if let Some(a) = village.attackers.iter_mut().find(|a| a.0 == attacker) {
            a.1 = ticks;
            return;
        }
        village.attackers.push((attacker, ticks));
    }

    /// `Village.getNearestAttacker(entity)`: the last of the nearest.
    pub(super) fn village_nearest_attacker(&self, v: usize, e: &EntityBase) -> Option<u64> {
        let mut best = f64::MAX;
        let mut found = None;
        for &(id, _) in &self.villages.arena[v].attackers {
            // (an attacker whose object is no longer kept keeps its last position; one nothing is known of cannot be measured)
            let (ox, oy, oz) = match self.entity_or_ghost(id) {
                Some(o) => (o.base().x, o.base().y, o.base().z),
                None => match self.removed_positions.get(&id) {
                    Some(&p) => p,
                    None => continue,
                },
            };
            let d = dist_sq(e, ox, oy, oz);
            if !(d > best) {
                found = Some(id);
                best = d;
            }
        }
        found
    }

    /// `Village.getNearestPlayer(entity)`: among the players of bad reputation (the names in `TreeMap` order) that are in the
    /// world, the last of the nearest.
    pub(super) fn village_nearest_player(&self, v: usize, e: &EntityBase) -> Option<u64> {
        let mut best = f64::MAX;
        let mut found = None;
        let village = &self.villages.arena[v];
        for name in village.reputations.keys() {
            if village.has_bad_reputation(name) {
                if let Some(id) = self.player_by_name(name) {
                    let o = self.entity_map[&id].base();
                    let d = dist_sq(e, o.x, o.y, o.z);
                    if !(d > best) {
                        found = Some(id);
                        best = d;
                    }
                }
            }
        }
        found
    }

    /// `VillagerEntity.setAttacker(attacker)` (after `LivingEntity.setAttacker`): the village lists the attacker; a player's
    /// reputation falls by 1 (3 for a baby) and a living villager shows its anger (entity event 13).
    pub(super) fn villager_set_attacker(&mut self, e: &EntityBase, l: &LivingBase, a: Attacker) {
        let Some(v) = l.village else { return };
        // VOX: a bandit is no villager of the village: hitting it makes no aggressor and costs no reputation
        if self.vox.as_ref().is_some_and(|x| x.snap.get(&e.network_id).is_some_and(|r| r.bandit)) {
            return;
        }
        self.village_add_or_update_attacker(v, a.id);
        // VOX-GUARD (playtest 0.7.16 item 6): a monster that hurts a villager puts the village's guards on alert (they wake, arm quickly and go there)
        if !a.player && self.vox.is_some() && matches!(self.entity_or_ghost(a.id), Some(Entity::PathMob(o)) if is_monster_kind(o.kind)) {
            self.vox_guard_alert(v, (crate::math_helper::floor_d(e.x), crate::math_helper::floor_d(e.y), crate::math_helper::floor_d(e.z)));
            self.vox_monster_hit_villager(a.id);
        }
        if a.player && self.vox.is_some() {
            // VOX H3: the guards' aggressor list (a stranger that hit a villager is a target until it dies)
            self.vox_note_aggressor(v, a.id);
        }
        if a.player {
            let delta = if l.baby { -3 } else { -1 };
            let name = self.player_name_of(a.id);
            self.villages.arena[v].update_reputation(&name, delta);
            if !e.removed && l.health > 0.0 {
                self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 13 });
            }
        }
    }

    /// `VillagerEntity.die(source)` (before `LivingEntity.die`): a player killer costs reputation 2, a monster stops the village
    /// mating, and so does a death without an attacker with a player within 16 blocks.
    pub(super) fn villager_die_hook(&mut self, e: &EntityBase, l: &LivingBase, attacker: Option<Attacker>) {
        if self.vox.is_some() {
            // VOX-THREATS hook 3b: a death by a threat mob counts against the threat's loss caps
            self.vox_threat_died(e, attacker);
            self.vox_chron_death(e, l, attacker);
            if self.vox_villager_died(e, l) {
                // VOX: a bandit's death costs no reputation (the village does not mourn it)
                return;
            }
        }
        let Some(v) = l.village else { return };
        match attacker {
            Some(a) => {
                if a.player {
                    let name = self.player_name_of(a.id);
                    self.villages.arena[v].update_reputation(&name, -2);
                } else if matches!(self.entity_or_ghost(a.id), Some(Entity::PathMob(o)) if is_monster_kind(o.kind)) {
                    self.villages.arena[v].stop_mating();
                } else if self.entity_or_ghost(a.id).is_none() && self.removed_monster.contains(&a.id) {
                    // (its object is no longer kept: what was recorded when it left says it was a monster)
                    self.villages.arena[v].stop_mating();
                }
            }
            None => {
                if self.nearest_player(e.x, e.y, e.z, 16.0).is_some() {
                    self.villages.arena[v].stop_mating();
                }
            }
        }
    }

    /// `IronGolemEntity.die(source)` (before `LivingEntity.die`): a village-made golem killed by a player costs 5 reputation.
    pub(super) fn golem_die_hook(&mut self, l: &LivingBase) {
        if !l.golem_player_created {
            if let (Some(p), Some(v)) = (l.attacking_player, l.village) {
                let name = self.player_name_of(p);
                self.villages.arena[v].update_reputation(&name, -5);
            }
        }
    }

    // ---- the golem's tick

    /// `IronGolemEntity.mobAiTick` (after the navigation): every 70 + `nextInt(50)` ticks the nearest village within 32 sets
    /// its home (0.6 of the radius).
    pub(super) fn golem_ai_tick(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx) {
        ax.vil.golem_cooldown -= 1;
        if ax.vil.golem_cooldown <= 0 {
            ax.vil.golem_cooldown = 70 + l.random.next_int_bounded(50);
            let (fx, fy, fz) = (floor_d(e.x), floor_d(e.y), floor_d(e.z));
            ax.vil.village = self.villages.nearest_village(fx, fy, fz, 32);
            l.village = ax.vil.village;
            match ax.vil.village {
                None => ax.vil.home_radius = -1.0,
                Some(v) => {
                    let village = &self.villages.arena[v];
                    ax.vil.home = village.center;
                    ax.vil.home_radius = (village.radius as f32 * 0.6f32) as i32 as f32;
                }
            }
        }
    }

    /// `IronGolemEntity.mobTick` after `super.mobTick()`: the attack and look timers count down; a moving golem now and then
    /// kicks up dust from the block below (the particle's arguments draw from its Random).
    pub(super) fn iron_golem_mob_tick(&mut self, c: &mut PathMob) {
        if c.vil.golem_attack_ticks > 0 {
            c.vil.golem_attack_ticks -= 1;
        }
        if c.vil.golem_looking_ticks > 0 {
            c.vil.golem_looking_ticks -= 1;
        }
        let (vx, vz) = (c.base.velocity_x, c.base.velocity_z);
        if vx * vx + vz * vz > 2.5000003E-7f32 as f64 && c.living.random.next_int_bounded(5) == 0 {
            let (x, y, z) = (floor_d(c.base.x), floor_d(c.base.y - 0.2f32 as f64 - c.base.eye_height as f64), floor_d(c.base.z));
            let id = self.get_block(x, y, z);
            if id > 0 {
                // addParticle("tilecrack_..."): x, z and the two velocities draw
                for _ in 0..4 {
                    c.living.random.next_float();
                }
            }
        }
    }

    /// `SnowGolemEntity.mobTick` after `super.mobTick()`: rain and water hurt it (drowning damage), a hot biome burns it, and
    /// it leaves snow on the four cells round its feet where the biome is cold.
    pub(super) fn snow_golem_mob_tick(&mut self, c: &mut PathMob) {
        let (fx, fy, fz) = (floor_d(c.base.x), floor_d(c.base.y), floor_d(c.base.z));
        if c.living.in_water || self.is_raining_at(fx, fy, fz) {
            Self::living_take_damage(self, &mut c.base, &mut c.living, 1.0, true, true, None);
        }
        let (bx, bz) = (floor_d(c.base.x), floor_d(c.base.z));
        if self.get_biome(bx, bz).temperature > 1.0f32 {
            // (DamageSource.ON_FIRE)
            c.living.damage_flags = crate::entity::DamageFlags::FIRE;
            Self::living_take_damage(self, &mut c.base, &mut c.living, 1.0, true, false, None);
        }
        for i in 0..4 {
            let x = floor_d(c.base.x + ((i % 2 * 2 - 1) as f32 * 0.25f32) as f64);
            let y = floor_d(c.base.y);
            let z = floor_d(c.base.z + ((i / 2 % 2 * 2 - 1) as f32 * 0.25f32) as f64);
            if self.get_block(x, y, z) == 0 && self.biome_at(x, y, z).temperature < 0.8f32 && crate::block_logic::can_be_placed(self, 78, x, y, z) {
                self.set_block_with_metadata(x, y, z, 78, 0, 3);
            }
        }
    }

    // ---- mobs hurting mobs

    /// `Entity.takeDamage(DamageSource.mob(attacker), amount)` for any target a mob attacks: the player's damage, or a mob's
    /// own `takeDamage` chain (see [`World::pathmob_take_damage`]). False if nothing was taken.
    pub(super) fn mob_deal_damage(&mut self, attacker: Attacker, target: u64, amount: f32) -> bool {
        match self.entity_map.get(&target) {
            Some(Entity::Player(pl)) => {
                let mut p = pl.clone();
                let hit = self.player_take_damage(&mut p, super::mining::PlayerDamage::Mob { id: attacker.id, x: attacker.x, z: attacker.z }, amount);
                self.entity_map.insert(target, Entity::Player(p));
                hit
            }
            Some(Entity::PathMob(_)) => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = self.pathmob_take_damage(&mut m, attacker, amount);
                self.entity_map.insert(target, Entity::PathMob(m));
                hit
            }
            // a bat: LivingEntity.takeDamage (a roosting bat wakes up first)
            Some(Entity::Bat(_)) => {
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), Some(attacker));
                self.entity_map.insert(target, Entity::Bat(b));
                hit
            }
            // EnderCrystalEntity.takeDamage: any damage destroys it (its explosion)
            Some(Entity::Crystal(_)) => self.crystal_take_damage(target),
            // MinecartEntity / BoatEntity.takeDamage(mob source): the swing and the damage (no player: no creative break)
            Some(Entity::Minecart(_)) => {
                let Some(Entity::Minecart(mut m)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = self.minecart_take_damage(&mut m, amount, None);
                self.entity_map.insert(target, Entity::Minecart(m));
                hit
            }
            Some(Entity::Boat(_)) => {
                let Some(Entity::Boat(mut b)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = self.boat_take_damage(&mut b, amount, None);
                self.entity_map.insert(target, Entity::Boat(b));
                hit
            }
            // DecorationEntity.takeDamage(mob source): removed, its items dropped
            Some(Entity::Hanging(_)) => {
                let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&target) else { unreachable!() };
                let hit = self.hanging_take_damage(&mut h, None);
                self.entity_map.insert(target, Entity::Hanging(h));
                hit
            }
            // Entity.takeDamage: markDamaged, false
            Some(Entity::FallingBlock(_)) | Some(Entity::PrimedTnt(_)) => {
                self.entity_map.get_mut(&target).expect("entity").base_mut().damaged = true;
                false
            }
            // ProjectileEntity.takeDamage(mob source): a ghast's fireball is deflected along the attacker's look vector and the
            // attacker becomes its shooter (a small fireball refuses; a wither skull has no collision)
            Some(Entity::Fireball(_)) => {
                let Some(Entity::Fireball(mut other)) = self.entity_map.remove(&target) else { unreachable!() };
                let look = self.attacker_look_vector(attacker.id);
                let hit = Self::fireball_take_damage(&mut other, Some((attacker.id, look)), self.entity_network_id(attacker.id));
                self.entity_map.insert(target, Entity::Fireball(other));
                hit
            }
            // (NP3, D: the callers pass a `LivingEntity` target (a golem's, a wolf's, a monster's: player, mob or bat, all above) or an
            // entity with a collision box (a wither skull's hit: boat, cart, hanging, crystal, falling block, TNT, fireball, all above);
            // an item, an orb, an arrow, a throwable, a bobber, a firework or an eye has neither)
            other => panic!("a mob hurting {other:?} is not ported"),
        }
    }

    /// The `takeDamage(DamageSource.mob(attacker), amount)` of a mob target (taken out of the map): `MonsterEntity.takeDamage`
    /// makes the attacker its walk target, an animal flees (`AnimalEntity.takeDamage`), the rest is
    /// `LivingEntity.takeDamage`.
    pub(super) fn pathmob_take_damage(&mut self, m: &mut PathMob, attacker: Attacker, amount: f32) -> bool {
        self.pathmob_take_damage_src(m, Some(attacker), amount, false)
    }

    /// [`World::pathmob_take_damage`] for a source that bypasses armour or not (`DamageSource.magic(target, thrower)`
    /// does), with an optional attacker (`source.getAttacker()`: an explosion with no living source has none, D184).
    /// Each kind's `takeDamage` override in vanilla's order: the monsters (`MonsterEntity.takeDamage`: the attacker
    /// becomes the walk target unless it is the rider, the vehicle or itself; `null` compares equal to a missing rider
    /// or vehicle), the pigman's anger and the enderman's rage (a player's blow), the zombies' reinforcements, the
    /// animals (the flee cooldown, no walk target, out of love; a horse ignores its rider), the rest
    /// `LivingEntity.takeDamage`.
    pub(super) fn pathmob_take_damage_src(&mut self, m: &mut PathMob, attacker: Option<Attacker>, amount: f32, bypasses_armor: bool) -> bool {
        let attacker_id = attacker.map(|a| a.id);
        let base_kind = m.kind;
        match m.kind {
            MobKind::Zombie | MobKind::ZombiePigman | MobKind::Skeleton | MobKind::Spider | MobKind::CaveSpider | MobKind::Silverfish | MobKind::Witch | MobKind::Creeper | MobKind::Blaze | MobKind::Enderman | MobKind::Wither => {
                let PathMob { base, living, mob, ender, pigman, silverfish_delay, .. } = m;
                let mut parts = super::reinforce::MonsterParts { mob, ender: Some(ender), pigman: Some(pigman), silverfish_delay: Some(silverfish_delay) };
                let kind = base_kind;
                self.monster_take_damage_parts(base, living, &mut parts, kind, attacker, amount, bypasses_armor, None)
            }
            // (a slime is no MonsterEntity: no walk target)
            MobKind::Villager | MobKind::IronGolem | MobKind::SnowGolem | MobKind::Slime | MobKind::MagmaCube | MobKind::Ghast | MobKind::Squid => Self::living_take_damage_from(self, &mut m.base, &mut m.living, amount, bypasses_armor, false, None, attacker),
            MobKind::Chicken | MobKind::Pig | MobKind::Cow | MobKind::MushroomCow | MobKind::Sheep | MobKind::Ocelot | MobKind::Wolf | MobKind::Horse => {
                // HorseBaseEntity.takeDamage: its rider's blows do nothing
                if m.kind == MobKind::Horse && m.base.rider.is_some() && m.base.rider == attacker_id {
                    return false;
                }
                // AnimalEntity.takeDamage
                m.fast_movement_cooldown = 60;
                m.mob.walk_target = None;
                m.in_love = 0;
                Self::living_take_damage_from(self, &mut m.base, &mut m.living, amount, bypasses_armor, false, None, attacker)
            }
            // EnderDragonEntity.takeDamage(source, amount) is `return false` (only its parts take damage): a golem in the End that
            // targets the dragon (it implements Monster) hits nothing (NP9: `oracle_np9end`)
            MobKind::EnderDragon => false,
        }
    }

    /// `IronGolemEntity.tryDamage(target)`: the arm swing (entity event 4), `7 + nextInt(15)` damage, the target thrown up by
    /// 0.4 on a hit, the throw sound.
    pub(super) fn iron_golem_try_damage(&mut self, e: &EntityBase, l: &mut LivingBase, ax: &mut AnimalCtx, target: u64) -> bool {
        ax.vil.golem_attack_ticks = 10;
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 4 });
        let amount = (7 + l.random.next_int_bounded(15)) as f32;
        let attacker = Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true, looting: 0 };
        let hit = self.mob_deal_damage(attacker, target, amount);
        if hit {
            if let Some(t) = self.entity_map.get_mut(&target) {
                t.base_mut().velocity_y += 0.4f32 as f64;
            }
        }
        self.living_sound(e, "mob.irongolem.throw", 1.0f32, 1.0f32);
        hit
    }

    /// VOX: the melee hit of a guard or a bandit (a villager with a melee goal): its ATTACK_DAMAGE attribute (1 for a villager loaded
    /// from a save without one) on the target, no enchantments, thorns or knockback.
    pub(super) fn vox_villager_try_damage(&mut self, e: &EntityBase, l: &mut LivingBase, target: u64) -> bool {
        // (review 1124 #3, user rule 2026-11-21: never the sword on a creeper - whatever the hand holds when a creeper walks into reach)
        if self.vox.is_some() && matches!(self.entity_map.get(&target), Some(Entity::PathMob(o)) if o.kind == MobKind::Creeper) {
            return false;
        }
        let amount = l.attack_damage_value().unwrap_or(1.0) as f32;
        let attacker = Attacker { id: e.id, x: e.x, y: e.y, z: e.z, player: false, living: true, looting: 0 };
        let hit = self.mob_deal_damage(attacker, target, amount);
        if hit {
            // H2: the sword wears when it strikes (nothing without the overhaul's work switch)
            self.vox_guard_strike_wear(l);
        }
        hit
    }

    // ---- the golem's goals (routed from the villager goals)

    /// `IronGolemEntity.setLookingAtVillager(bool)` of the golem itself.
    fn golem_set_looking(&mut self, e: &EntityBase, ax: &mut AnimalCtx, looking: bool) {
        ax.vil.golem_looking_ticks = if looking { 400 } else { 0 };
        self.entity_notify(EntityEvent::Status { entity: e.network_id, status: 11 });
    }

    /// `GoToEntityTargetGoal`, `IronGolemLookGoal` and `FollowGolemGoal`: `canStart`.
    pub(super) fn golem_goal_can_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, goal: &mut Goal, ax: &AnimalCtx) -> bool {
        match goal {
            Goal::MoveTowardsTarget { max_distance, target, pos, .. } => {
                let Some(t) = ax.attack_target else { return false };
                *target = Some(t);
                let (tx, ty, tz, ..) = self.target_body(t).expect("the attack target is a living body");
                if dist_sq(e, tx, ty, tz) > (*max_distance * *max_distance) as f64 {
                    return false;
                }
                // getTargetAwayFromPosition(entity, 16, 7, the target): towards it
                let so = (tx - e.x, ty - e.y, tz - e.z);
                // (`getVec3dPool().create(target.x, target.y, target.z)`)
                self.vec3_pool.create_n(1);
                let Some((x, y, z)) = self.target_finder_ext(e, l, Some(&ax.vil), 16, 7, Some(so), |_w, _x, _y, _z| 0.0f32) else { return false };
                *pos = (x as f64, y as f64, z as f64);
                true
            }
            Goal::IronGolemLook { villager, .. } => {
                if self.ambient_darkness >= 4 {
                    return false;
                }
                if l.random.next_int_bounded(8000) != 0 {
                    return false;
                }
                let b = e.shape.grown(6.0, 2.0, 6.0);
                *villager = self.nearest_entity_of_class(e, LookClass::Villager, &b);
                villager.is_some()
            }
            Goal::FollowGolem { golem, .. } => {
                if ax.age >= 0 {
                    return false;
                }
                if self.ambient_darkness >= 4 {
                    return false;
                }
                let b = e.shape.grown(6.0, 2.0, 6.0);
                let list = self.entities_of_class(LookClass::IronGolem, &b);
                if list.is_empty() {
                    return false;
                }
                for id in list {
                    if matches!(self.entity_map.get(&id), Some(Entity::PathMob(g)) if g.vil.golem_looking_ticks > 0) {
                        *golem = Some(id);
                        break;
                    }
                }
                golem.is_some()
            }
            other => unreachable!("{other:?} is not a golem goal"),
        }
    }

    /// `shouldContinue`.
    pub(super) fn golem_goal_should_continue(&mut self, e: &EntityBase, nav: &Navigation, goal: &mut Goal) -> bool {
        match goal {
            Goal::MoveTowardsTarget { max_distance, target, .. } => {
                let t = target.expect("started with a target");
                if nav.is_done() || !self.entity_alive(t) {
                    return false;
                }
                let (tx, ty, tz, ..) = self.target_body(t).expect("a living body");
                dist_sq(e, tx, ty, tz) < (*max_distance * *max_distance) as f64
            }
            Goal::IronGolemLook { countdown, .. } => *countdown > 0,
            Goal::FollowGolem { golem, .. } => {
                let g = golem.expect("started with a golem");
                match self.entity_or_ghost(g) {
                    Some(Entity::PathMob(g)) => g.vil.golem_looking_ticks > 0,
                    // (the object is no longer kept: the goal ends)
                    _ => false,
                }
            }
            other => unreachable!("{other:?} is not a golem goal"),
        }
    }

    /// `start`.
    pub(super) fn golem_goal_start(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::MoveTowardsTarget { speed, pos, .. } => {
                let (p, s) = (*pos, *speed);
                self.nav_move_to(e, l, nav, p.0, p.1, p.2, s, ax.safe_fall);
            }
            Goal::IronGolemLook { countdown, .. } => {
                *countdown = 400;
                self.golem_set_looking(e, ax, true);
            }
            Goal::FollowGolem { golem, golem_looking_ticks, following } => {
                *golem_looking_ticks = l.random.next_int_bounded(320);
                *following = false;
                // golem.getNavigation().stop()
                if let Some(Entity::PathMob(g)) = self.entity_map.get_mut(&golem.expect("started with a golem")) {
                    g.nav.path = None;
                }
            }
            other => unreachable!("{other:?} is not a golem goal"),
        }
    }

    /// `stop`.
    pub(super) fn golem_goal_stop(&mut self, e: &EntityBase, nav: &mut Navigation, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::MoveTowardsTarget { target, .. } => *target = None,
            Goal::IronGolemLook { villager, .. } => {
                self.golem_set_looking(e, ax, false);
                *villager = None;
            }
            Goal::FollowGolem { golem, .. } => {
                *golem = None;
                nav.path = None;
            }
            other => unreachable!("{other:?} is not a golem goal"),
        }
    }

    /// `tick`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn golem_goal_tick(&mut self, e: &mut EntityBase, l: &mut LivingBase, nav: &mut Navigation, look: &mut LookControl, goal: &mut Goal, ax: &mut AnimalCtx) {
        match goal {
            Goal::MoveTowardsTarget { .. } => {}
            Goal::IronGolemLook { villager, countdown } => {
                let v = villager.expect("active with a villager");
                let (x, y, z, eye, ..) = self.target_body(v).expect("a looked-at villager is a living body");
                look.look_at(x, y + eye as f64, z, 30.0, 30.0);
                *countdown -= 1;
            }
            Goal::FollowGolem { golem, golem_looking_ticks, following } => {
                let g = golem.expect("active with a golem");
                let (x, y, z, eye, min_y, _) = self.target_body(g).expect("a followed golem is a living body");
                look.look_at(x, y + eye as f64, z, 30.0, 30.0);
                // (a golem that left the world is still the object the goal holds)
                let looking = match self.entity_or_ghost(g) {
                    Some(Entity::PathMob(o)) => o.vil.golem_looking_ticks,
                    _ => unreachable!(),
                };
                if looking == *golem_looking_ticks {
                    self.nav_move_to_entity(e, l, nav, (x, min_y, z), 0.5, ax.safe_fall);
                    *following = true;
                }
                if *following && dist_sq(e, x, y, z) < 4.0 {
                    // golem.setLookingAtVillager(false)
                    let nid = if let Some(Entity::PathMob(o)) = self.entity_or_ghost_mut(g) {
                        o.vil.golem_looking_ticks = 0;
                        o.base.network_id
                    } else {
                        unreachable!()
                    };
                    self.entity_notify(EntityEvent::Status { entity: nid, status: 11 });
                    nav.path = None;
                }
            }
            other => unreachable!("{other:?} is not a golem goal"),
        }
    }
}

impl World {
    /// `PumpkinBlock.onAdded` (a pumpkin or a jack o'lantern was set at the position): two snow blocks below make a snow golem,
    /// two iron blocks below with one more on each side of the lower one (along x, else along z) an iron golem made by a
    /// player. The blocks go (flags 2), the golem appears, the particles draw `World.random` 360 times.
    pub(super) fn pumpkin_on_added(&mut self, x: i32, y: i32, z: i32) {
        if self.get_block(x, y - 1, z) == 80 && self.get_block(x, y - 2, z) == 80 {
            self.set_block_with_metadata(x, y, z, 0, 0, 2);
            self.set_block_with_metadata(x, y - 1, z, 0, 0, 2);
            self.set_block_with_metadata(x, y - 2, z, 0, 0, 2);
            let mut g = self.new_snow_golem(0.0, 0.0, 0.0);
            Self::set_position_and_angles(&mut g.base, &mut g.living, x as f64 + 0.5, y as f64 - 1.95, z as f64 + 0.5, 0.0, 0.0);
            self.add_entity(Entity::PathMob(Box::new(g)));
            self.update_neighbors(x, y, z, 0);
            self.update_neighbors(x, y - 1, z, 0);
            self.update_neighbors(x, y - 2, z, 0);
            // 120 x addParticle("snowshovel", x + nextDouble(), y - 2 + nextDouble() * 2.5, z + nextDouble(), 0, 0, 0)
            for _ in 0..120 {
                self.random.next_double();
                self.random.next_double();
                self.random.next_double();
            }
        } else if self.get_block(x, y - 1, z) == 42 && self.get_block(x, y - 2, z) == 42 {
            let along_x = self.get_block(x - 1, y - 1, z) == 42 && self.get_block(x + 1, y - 1, z) == 42;
            let along_z = self.get_block(x, y - 1, z - 1) == 42 && self.get_block(x, y - 1, z + 1) == 42;
            if along_x || along_z {
                self.set_block_with_metadata(x, y, z, 0, 0, 2);
                self.set_block_with_metadata(x, y - 1, z, 0, 0, 2);
                self.set_block_with_metadata(x, y - 2, z, 0, 0, 2);
                if along_x {
                    self.set_block_with_metadata(x - 1, y - 1, z, 0, 0, 2);
                    self.set_block_with_metadata(x + 1, y - 1, z, 0, 0, 2);
                } else {
                    self.set_block_with_metadata(x, y - 1, z - 1, 0, 0, 2);
                    self.set_block_with_metadata(x, y - 1, z + 1, 0, 0, 2);
                }
                let mut g = self.new_iron_golem(0.0, 0.0, 0.0);
                g.living.golem_player_created = true;
                Self::set_position_and_angles(&mut g.base, &mut g.living, x as f64 + 0.5, y as f64 - 1.95, z as f64 + 0.5, 0.0, 0.0);
                self.add_entity(Entity::PathMob(Box::new(g)));
                // 120 x addParticle("snowballpoof", x + nextDouble(), y - 2 + nextDouble() * 3.9, z + nextDouble(), 0, 0, 0)
                for _ in 0..120 {
                    self.random.next_double();
                    self.random.next_double();
                    self.random.next_double();
                }
                self.update_neighbors(x, y, z, 0);
                self.update_neighbors(x, y - 1, z, 0);
                self.update_neighbors(x, y - 2, z, 0);
                if along_x {
                    self.update_neighbors(x - 1, y - 1, z, 0);
                    self.update_neighbors(x + 1, y - 1, z, 0);
                } else {
                    self.update_neighbors(x, y - 1, z - 1, 0);
                    self.update_neighbors(x, y - 1, z + 1, 0);
                }
            }
        }
    }
}

impl World {
    /// `new SnowballEntity(world, thrower)` for a mob thrower (`ThrownEntity(world, living)`): at its eyes, 0.16 back and 0.1
    /// lower, aimed by its yaw and pitch with speed 0.4 and `dispense(..., 1.5, 1.0)` (the entity's own Random).
    fn new_snowball_by_mob(&self, thrower: u64, e: &EntityBase, l: &LivingBase) -> crate::entity::ThrownEntity {
        let mut t = crate::entity::ThrownEntity::new(crate::entity::ThrownKind::Snowball, 0.0, 0.0, 0.0, self.entity_randoms);
        let pi = std::f32::consts::PI;
        let (yaw, pitch) = (e.yaw, l.pitch);
        t.thrower = Some(thrower);
        // (the only mob that throws snowballs is the snow golem: `snow_golem_ranged_attack`)
        t.by_snow_golem = true;
        t.base.yaw = yaw;
        t.pitch = pitch;
        let x = e.x - (crate::math_helper::cos(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        let y = e.y + l.eye_height(e) as f64 - 0.1f32 as f64;
        let z = e.z - (crate::math_helper::sin(yaw / 180.0f32 * pi) * 0.16f32) as f64;
        t.base.set_position(x, y, z);
        t.base.eye_height = 0.0;
        let var3 = 0.4f32;
        let vx = -crate::math_helper::sin(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vz = crate::math_helper::cos(yaw / 180.0f32 * pi) * crate::math_helper::cos(pitch / 180.0f32 * pi) * var3;
        let vy = -crate::math_helper::sin(pitch / 180.0f32 * pi) * var3;
        t.dispense(vx as f64, vy as f64, vz as f64, 1.5f32, 1.0f32);
        t
    }

    /// `SnowGolemEntity.doRangedAttack(target, range)`: a snowball thrown at the target's chest, lobbed up by a fifth of the
    /// distance (speed 1.6, divergence 12), the bow sound, the snowball added.
    pub(super) fn snow_golem_ranged_attack(&mut self, e: &EntityBase, l: &mut LivingBase, target: u64) {
        let mut ball = self.new_snowball_by_mob(e.id, e, l);
        let (tx, ty, tz, eye, ..) = self.target_body(target).expect("the target of a snow golem");
        let dx = tx - e.x;
        let dy = ty + eye as f64 - 1.1f32 as f64 - ball.base.y;
        let dz = tz - e.z;
        let f = crate::math_helper::sqrt_d(dx * dx + dz * dz) * 0.2f32;
        ball.dispense(dx, dy + f as f64, dz, 1.6f32, 12.0f32);
        let pitch = 1.0f32 / (l.random.next_float() * 0.4f32 + 0.8f32);
        self.living_sound(e, "random.bow", 1.0f32, pitch);
        self.add_entity(Entity::Thrown(ball));
    }
}
