//! Lightning (D200): `LightningBoltEntity` and `Entity.struckByLightning`. A bolt is a global entity: made by
//! `ServerWorld.tickChunks` (a thunderstorm's random strike) or by a test, it sets fire around it at difficulty 2 and
//! above, and for its first stages (and again after each "fire attempt") strikes every entity within 3 blocks
//! (`Entity.struckByLightning`: 5 fire damage and burning; a pig becomes a zombie pigman; a creeper is charged).

use super::*;
use crate::math_helper::{floor_d, sqrt_d};
use crate::entity::{Entity, LightningBolt, MobKind};
use mc_jvm::JavaRandom;

/// `Block.FIRE`.
const FIRE_BLOCK: i32 = 51;

impl World {
    /// `new LightningBoltEntity(world, x, y, z)`: the entity's constructor takes the next network id and entity Random seed;
    /// the bolt draws its render seed and its number of fire attempts, and at difficulty 2 or above (gamerule `doFireTick`
    /// on, the area around it loaded) lights a fire at its own position and four more at random spots within one block
    /// (a free position where fire can stand).
    pub fn new_lightning_bolt(&mut self, x: f64, y: f64, z: f64) -> LightningBolt {
        let mut base = crate::entity::EntityBase::new();
        base.network_id = self.next_network_id;
        self.next_network_id += 1;
        let random = JavaRandom::new(self.entity_randoms);
        self.entity_randoms += 1;
        // setPositionAndAngles(x, y, z, 0, 0) (a global entity's height offset is 0)
        base.yaw = 0.0;
        base.set_position(x, y, z);
        let seed = random.next_long();
        let fire_attempts = random.next_int_bounded(3) + 1;
        let bolt = LightningBolt { base, random, stage: 2, seed, fire_attempts, in_water: false };
        // (!world.isMultiplayer && doFireTick (default on) && difficulty >= 2 && isAreaLoaded(.., 10))
        if !self.is_multiplayer
            && self.game_rules.get_bool("doFireTick") && self.difficulty >= 2 && self.is_area_loaded(floor_d(x), floor_d(y), floor_d(z), 10) {
            let (bx, by, bz) = (floor_d(x), floor_d(y), floor_d(z));
            if self.get_block(bx, by, bz) == 0 && self.fire_can_be_placed(bx, by, bz) {
                self.set_block_with_metadata(bx, by, bz, FIRE_BLOCK, 0, 3);
            }
            for _ in 0..4 {
                let fx = floor_d(x) + bolt.random.next_int_bounded(3) - 1;
                let fy = floor_d(y) + bolt.random.next_int_bounded(3) - 1;
                let fz = floor_d(z) + bolt.random.next_int_bounded(3) - 1;
                if self.get_block(fx, fy, fz) == 0 && self.fire_can_be_placed(fx, fy, fz) {
                    self.set_block_with_metadata(fx, fy, fz, FIRE_BLOCK, 0, 3);
                }
            }
        }
        bolt
    }

    /// `ServerWorld.addGlobalEntity(new LightningBoltEntity(this, x, y, z))`: listed with the global entities and sent to the
    /// players within 512 blocks.
    pub fn add_lightning_bolt(&mut self, x: f64, y: f64, z: f64) {
        let bolt = self.new_lightning_bolt(x, y, z);
        self.lightning_strikes.push((floor_d(x), floor_d(y), floor_d(z)));
        let (network_id, bx, by, bz) = (bolt.base.network_id, bolt.base.x, bolt.base.y, bolt.base.z);
        self.global_entities.push(bolt);
        self.entity_notify(EntityEvent::GlobalEntity { network_id, x: bx, y: by, z: bz });
    }

    /// `ClientNetworkHandler.handleAddGlobalEntity` (type 1): `new LightningBoltEntity(world, x, y, z)` of a client world (no fire),
    /// `networkId = packet.id`, `world.addGlobalEntity(bolt)` (no packet: a client sends nothing).
    pub fn client_add_lightning_bolt(&mut self, network_id: i32, x: f64, y: f64, z: f64) {
        let mut bolt = self.new_lightning_bolt(x, y, z);
        bolt.base.network_id = network_id;
        self.global_entities.push(bolt);
    }

    /// `FireBlock.canBePlaced`: a solid top below, or a flammable neighbour.
    fn fire_can_be_placed(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.has_solid_top(x, y - 1, z) || self.fire_has_flammable_neighbor(x, y, z)
    }

    /// `World.tickEntities`' first loop: the global entities tick (`ticks++`, then `tick()`), one that removed itself leaves.
    pub fn tick_global_entities(&mut self) {
        if self.global_entities.is_empty() {
            return;
        }
        let mut list = std::mem::take(&mut self.global_entities);
        let mut i = 0;
        while i < list.len() {
            list[i].base.ticks += 1;
            self.lightning_tick(&mut list[i]);
            if list[i].base.removed {
                list.remove(i);
            } else {
                i += 1;
            }
        }
        // (nothing adds a global entity while they tick)
        assert!(self.global_entities.is_empty(), "a global entity added while the global entities tick is not ported");
        self.global_entities = list;
    }

    /// `LightningBoltEntity.tick`.
    fn lightning_tick(&mut self, b: &mut LightningBolt) {
        self.lightning_base_tick(b);
        let (x, y, z) = (b.base.x, b.base.y, b.base.z);
        if b.stage == 2 {
            // (the 6-argument `World.playSound` only calls the listeners: a client's is empty, the packet 62 is what is heard)
            let pitch = 0.8f32 + b.random.next_float() * 0.2f32;
            if !self.is_multiplayer {
                self.entity_notify(EntityEvent::Sound { name: "ambient.weather.thunder", x, y, z, volume: 10000.0f32, pitch, except: None });
            }
            let pitch = 0.5f32 + b.random.next_float() * 0.2f32;
            if !self.is_multiplayer {
                self.entity_notify(EntityEvent::Sound { name: "random.explode", x, y, z, volume: 2.0f32, pitch, except: None });
            }
        }
        b.stage -= 1;
        if b.stage < 0 {
            if b.fire_attempts == 0 {
                b.base.removed = true;
            } else if b.stage < -b.random.next_int_bounded(10) {
                b.fire_attempts -= 1;
                b.stage = 1;
                b.seed = b.random.next_long();
                if !self.is_multiplayer && self.game_rules.get_bool("doFireTick") && self.is_area_loaded(floor_d(x), floor_d(y), floor_d(z), 10) {
                    let (bx, by, bz) = (floor_d(x), floor_d(y), floor_d(z));
                    if self.get_block(bx, by, bz) == 0 && self.fire_can_be_placed(bx, by, bz) {
                        self.set_block_with_metadata(bx, by, bz, FIRE_BLOCK, 0, 3);
                    }
                }
            }
        }
        if b.stage >= 0 && self.is_multiplayer {
            // a client flashes the sky instead of striking
            self.lightning_cooldown = 2;
        } else if b.stage >= 0 {
            let r = 3.0;
            let area = crate::entity::Aabb::new(x - r, y - r, z - r, x + r, y + 6.0 + r, z + r);
            for id in self.entities_in_box(None, &area) {
                self.struck_by_lightning(id);
            }
        }
    }

    /// `Entity.baseTick` of a bolt (it never moves, burns or rides): the water check - the box lowered by 0.4 and shrunk by
    /// 0.001; entering water, unless on the first tick, splashes (the sound, then 3 and 2 floats per particle from its own
    /// Random) -, lava and the void (which do nothing to a bolt).
    fn lightning_base_tick(&mut self, b: &mut LightningBolt) {
        let area = b.base.shape.grown(0.0, -0.4f32 as f64, 0.0).contract(0.001, 0.001, 0.001);
        if self.apply_liquid_drag_pub(&area, Material::Water, &mut b.base) {
            if !b.in_water && !b.base.first_tick {
                let e = &b.base;
                let mut volume = sqrt_d(e.velocity_x * e.velocity_x * 0.2f32 as f64 + e.velocity_y * e.velocity_y + e.velocity_z * e.velocity_z * 0.2f32 as f64) * 0.2f32;
                if volume > 1.0f32 {
                    volume = 1.0f32;
                }
                let pitch = 1.0f32 + (b.random.next_float() - b.random.next_float()) * 0.4f32;
                // (`Entity.playSound(entity, ..)` only calls the listeners: the client's is empty)
                if !self.is_multiplayer {
                    self.entity_notify(EntityEvent::Sound { name: "liquid.splash", x: e.x, y: e.y, z: e.z, volume, pitch, except: None });
                }
                let n = 1.0f32 + b.base.width * 20.0f32;
                let mut k = 0;
                while (k as f32) < n {
                    b.random.next_float();
                    b.random.next_float();
                    b.random.next_float();
                    k += 1;
                }
                let mut k = 0;
                while (k as f32) < n {
                    b.random.next_float();
                    b.random.next_float();
                    k += 1;
                }
            }
            b.base.fall_distance = 0.0;
            b.in_water = true;
            b.base.on_fire_timer = 0;
        } else {
            b.in_water = false;
        }
        // the burning part of Entity.baseTick: takeDamage(ON_FIRE, 1) (Entity.takeDamage: marks it damaged) every 20 ticks
        if b.base.on_fire_timer > 0 {
            if b.base.on_fire_timer % 20 == 0 {
                b.base.damaged |= !b.base.invulnerable;
            }
            b.base.on_fire_timer -= 1;
        }
        let s = b.base.shape;
        let lava_box = crate::entity::Aabb::new(s.min_x + 0.1f32 as f64, s.min_y + 0.4f32 as f64, s.min_z + 0.1f32 as f64, s.max_x - 0.1f32 as f64, s.max_y - 0.4f32 as f64, s.max_z - 0.1f32 as f64);
        if self.contains_material_pub(&lava_box, Material::Lava) {
            // takeLavaDamage: takeDamage(LAVA, 4) marks it damaged, setOnFireFor(15) (a bolt wears nothing); the fall halves
            b.base.damaged |= !b.base.invulnerable;
            if b.base.on_fire_timer < 300 {
                b.base.on_fire_timer = 300;
            }
            b.base.fall_distance *= 0.5f32;
        }
        b.base.first_tick = false;
    }

    /// `entity.struckByLightning(bolt)` of the entity `id` (a pig, a creeper and the plain `Entity` version; the blocks of
    /// the entities that take no fire damage are noted below).
    fn struck_by_lightning(&mut self, id: u64) {
        let (is_pig, is_creeper) = match self.entity_map.get(&id) {
            Some(Entity::PathMob(m)) => (m.kind == MobKind::Pig, m.kind == MobKind::Creeper),
            Some(_) => (false, false),
            None => {
                // EnderDragonPart: takeFireDamage(5) -> takeDamage(FIRE, 5) -> the dragon's takeDamage(part, source, amount): the
                // dragon turns away (a fire source is neither a player's nor an explosion: no damage); then the part's own
                // onFireTimer++ (unobservable: parts do not tick)
                let Some((did, k)) = super::dragon::dragon_part_of(id) else { panic!("a lightning bolt striking an entity that is gone is not ported") };
                self.dragon_part_take_damage(did, k, super::dragon::DragonDamage::Other, 5.0f32);
                return;
            }
        };
        if is_pig {
            // PigEntity.struckByLightning: a zombie pigman at the pig's place and angles; the pig is removed
            let (x, y, z, yaw, pitch) = match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) => (m.base.x, m.base.y, m.base.z, m.base.yaw, m.living.pitch),
                _ => unreachable!(),
            };
            let mut pm = self.new_animal(MobKind::ZombiePigman, x, y, z);
            World::set_position_and_angles(&mut pm.base, &mut pm.living, x, y, z, yaw, pitch);
            self.add_entity(Entity::PathMob(Box::new(pm)));
            if let Some(e) = self.entity_map.get_mut(&id) {
                e.base_mut().removed = true;
            }
            return;
        }
        // Entity.struckByLightning: takeFireDamage(5), then onFireTimer++ (0: setOnFireFor(8))
        self.take_fire_damage(id, 5.0f32);
        if let Some(e) = self.entity_map.get_mut(&id) {
            let b = e.base_mut();
            b.on_fire_timer += 1;
            if b.on_fire_timer == 0 {
                self.entity_set_on_fire_for(id, 8);
            }
        }
        if is_creeper {
            // CreeperEntity.struckByLightning: synced entry 17 (powered) set
            if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&id) {
                m.creeper_powered = true;
            }
        }
    }

    /// `Entity.takeFireDamage(amount)`: `takeDamage(DamageSource.FIRE, amount)` unless the entity is immune to fire.
    fn take_fire_damage(&mut self, id: u64, amount: f32) {
        match self.entity_map.get(&id) {
            Some(Entity::Player(p)) => {
                if p.base.immune_to_fire {
                    return;
                }
                let mut p = p.clone();
                self.player_take_damage(&mut p, mining::PlayerDamage::Fire, amount);
                self.entity_map.insert(id, Entity::Player(p));
            }
            Some(Entity::PathMob(m)) => {
                if m.base.immune_to_fire {
                    return;
                }
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&id) else { unreachable!() };
                // (DamageSource.FIRE: fire protection counts, fire resistance refuses it)
                m.living.damage_flags = crate::entity::DamageFlags::FIRE;
                self.pathmob_take_damage_src(&mut m, None, amount, false);
                self.entity_map.insert(id, Entity::PathMob(m));
            }
            Some(Entity::Bat(b)) => {
                if b.base.immune_to_fire {
                    return;
                }
                // BatEntity.takeDamage: a roosting bat wakes (the roosting flag goes in), then LivingEntity.takeDamage
                let Some(Entity::Bat(mut b)) = self.entity_map.remove(&id) else { unreachable!() };
                b.living.damage_flags = crate::entity::DamageFlags::FIRE;
                Self::living_take_damage_from(self, &mut b.base, &mut b.living, amount, false, false, Some(&mut b.roosting), None);
                self.entity_map.insert(id, Entity::Bat(b));
            }
            Some(Entity::Item(_)) => {
                let Some(Entity::Item(it)) = self.entity_map.get_mut(&id) else { unreachable!() };
                if !it.base.immune_to_fire && !it.base.invulnerable {
                    items::small_take_damage(&mut it.base, &mut it.health, amount);
                }
            }
            Some(Entity::XpOrb(_)) => {
                let Some(Entity::XpOrb(o)) = self.entity_map.get_mut(&id) else { unreachable!() };
                if !o.base.immune_to_fire && !o.base.invulnerable {
                    items::small_take_damage(&mut o.base, &mut o.health, amount);
                }
            }
            Some(Entity::Boat(_) | Entity::Minecart(_)) => {
                // BoatEntity / MinecartEntity.takeDamage(FIRE, 5): 5 * 10 is past 40, the vehicle is destroyed at once (the vehicle
                // stays in the world while it takes the damage: its rider is put back on it first)
                let Some(mut t) = self.entity_map.get(&id).cloned() else { unreachable!() };
                if !t.base().immune_to_fire {
                    match &mut t {
                        Entity::Boat(b) => {
                            self.boat_take_damage(b, amount, None);
                        }
                        Entity::Minecart(m) => {
                            self.minecart_take_damage_src(m, amount, None, super::vehicles::CartHit { fire: true, explosive: false });
                        }
                        _ => unreachable!(),
                    }
                }
                self.entity_map.insert(id, t);
            }
            Some(Entity::Hanging(_)) => {
                // DecorationEntity.takeDamage(FIRE, 5): removed, marked damaged, onAttack(null): the item drops
                let Some(Entity::Hanging(mut h)) = self.entity_map.remove(&id) else { unreachable!() };
                if !h.base.immune_to_fire {
                    self.hanging_take_damage(&mut h, None);
                }
                self.entity_map.insert(id, Entity::Hanging(h));
            }
            Some(Entity::Fireball(_)) => {
                // ProjectileEntity.takeDamage (a small fireball is immune to fire; the large one is marked damaged and refuses: no attacker)
                let Some(Entity::Fireball(f)) = self.entity_map.get_mut(&id) else { unreachable!() };
                if !f.base.immune_to_fire {
                    Self::fireball_take_damage(f, None, 0);
                }
            }
            Some(Entity::Arrow(_) | Entity::Thrown(_) | Entity::Bobber(_) | Entity::FallingBlock(_) | Entity::PrimedTnt(_) | Entity::Firework(_) | Entity::EnderEye(_)) => {
                // Entity.takeDamage: only `markDamaged` (a velocity packet follows)
                let b = self.entity_map.get_mut(&id).expect("entity").base_mut();
                if !b.immune_to_fire && !b.invulnerable {
                    b.damaged = true;
                }
            }
            // EnderCrystalEntity.takeDamage(FIRE, 5): not immune to fire; any damage makes it explode (power 6)
            Some(Entity::Crystal(c)) => {
                if !c.base.immune_to_fire {
                    self.crystal_take_damage(id);
                }
            }
            // (the entity is gone: `struck_by_lightning` handles the dragon's parts before, nothing else leaves the map in the
            // middle of the global entities' tick)
            None => panic!("a lightning bolt striking an entity that is gone is not ported"),
        }
    }
}
