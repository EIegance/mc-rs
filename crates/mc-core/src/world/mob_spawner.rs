//! The mob spawner logic (D172, COV4): `MobSpawner.tick` (the delay, `spawnCount` entities placed within `spawnRange`, at most
//! `maxNearbyEntities` of the kind within the box, the player within `requiredPlayerRange`), `delay()` (with the weighted
//! `SpawnPotentials` pick), `prepareEntityForSpawning` (`initialize(null)`, or the entity's NBT merged with the next entry's
//! `SpawnData`), bug-for-bug. It runs for a spawner block (`MobSpawnerBlockEntity`) and for a spawner minecart
//! (`SpawnerMinecartEntity`, ticked after its `MinecartEntity.tick`, at the cart's floored position).
//!
//! Kinds: the mobs of the port (a golem and the wither among them), a bat, and the minecarts (rideable, chest, furnace, TNT,
//! hopper, spawner). Not ported (spawns nothing, one log line): an entity of the jar that the port does not make (items, arrows, boats,
//! ...); an entry whose NBT has a `Riding` mount spawns its mob without the mount, one that does not read back spawns nothing. A name no
//! entity has spawns nothing (`createSilently` gives null).

use super::*;
use crate::block_entity::{BlockEntity, MobSpawner, SpawnEntry};
use crate::entity::{Aabb, Entity, MobKind};

/// What `Entities.createSilently(name)` makes: a mob, a bat (`BatEntity`, not a `MobKind`), or a minecart of a variant (rideable 0,
/// chest 1, furnace 2, TNT 3, spawner 4, hopper 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpawnKind {
    Mob(MobKind),
    Bat,
    Cart(i32),
}

/// `Entities.createSilently(name, world)`'s class for a name; None for an unknown name.
fn kind_of_name(name: &str) -> Option<SpawnKind> {
    Some(match name {
        "MinecartRideable" => SpawnKind::Cart(0),
        "MinecartChest" => SpawnKind::Cart(1),
        "MinecartFurnace" => SpawnKind::Cart(2),
        "MinecartTNT" => SpawnKind::Cart(3),
        "MinecartSpawner" => SpawnKind::Cart(4),
        "MinecartHopper" => SpawnKind::Cart(5),
        "Bat" => SpawnKind::Bat,
        _ => SpawnKind::Mob(mob_kind_of_name(name)?),
    })
}

/// `Entities.createSilently(name, world)` for the mobs of the port; None for an unknown name.
fn mob_kind_of_name(name: &str) -> Option<MobKind> {
    Some(match name {
        "Chicken" => MobKind::Chicken,
        "Pig" => MobKind::Pig,
        "Cow" => MobKind::Cow,
        "MushroomCow" => MobKind::MushroomCow,
        "Sheep" => MobKind::Sheep,
        "Wolf" => MobKind::Wolf,
        "EntityHorse" => MobKind::Horse,
        "Villager" => MobKind::Villager,
        "Zombie" => MobKind::Zombie,
        "PigZombie" => MobKind::ZombiePigman,
        "Skeleton" => MobKind::Skeleton,
        "Creeper" => MobKind::Creeper,
        "Spider" => MobKind::Spider,
        "CaveSpider" => MobKind::CaveSpider,
        "Silverfish" => MobKind::Silverfish,
        "Witch" => MobKind::Witch,
        "Ozelot" => MobKind::Ocelot,
        "Squid" => MobKind::Squid,
        "Slime" => MobKind::Slime,
        "LavaSlime" => MobKind::MagmaCube,
        "Ghast" => MobKind::Ghast,
        "Blaze" => MobKind::Blaze,
        "Enderman" => MobKind::Enderman,
        "EnderDragon" => MobKind::EnderDragon,
        "VillagerGolem" => MobKind::IronGolem,
        "SnowMan" => MobKind::SnowGolem,
        "WitherBoss" => MobKind::Wither,
        _ => return None,
    })
}

/// The keys `Entities.register` knows that `kind_of_name` has nothing for (items, projectiles, a giant, a crystal, a boat ...): `createSilently`
/// makes them, so a spawner of one is a port gap. "Mob" and "Monster" are abstract classes (the constructor throws, `createSilently` returns
/// null) like any name no entity has.
fn unported_entity_name(name: &str) -> bool {
    matches!(
        name,
        "Item" | "XPOrb" | "LeashKnot" | "Painting" | "Arrow" | "Snowball" | "Fireball" | "SmallFireball" | "ThrownEnderpearl" | "EyeOfEnderSignal" | "ThrownPotion"
            | "ThrownExpBottle" | "ItemFrame" | "WitherSkull" | "PrimedTnt" | "FallingSand" | "FireworksRocketEntity" | "Boat" | "Minecart" | "Giant"
            | "EnderCrystal"
    )
}

/// `requested.isAssignableFrom(actual class)` for the mobs: a cave spider is a spider, a pigman a zombie, a magma cube a slime.
fn type_contains(requested: MobKind, actual: MobKind) -> bool {
    requested == actual
        || matches!((requested, actual), (MobKind::Spider, MobKind::CaveSpider) | (MobKind::Zombie, MobKind::ZombiePigman) | (MobKind::Slime, MobKind::MagmaCube))
}

/// `getEntitiesOfType(kind's class, box)` counts `e`: a mob of a type its class contains, or a minecart of the variant (the
/// three cart classes are leaves).
fn is_kind(kind: SpawnKind, e: &Entity) -> bool {
    match (kind, e) {
        (SpawnKind::Mob(k), Entity::PathMob(o)) => type_contains(k, o.kind),
        (SpawnKind::Bat, Entity::Bat(_)) => true,
        (SpawnKind::Cart(v), Entity::Minecart(o)) => o.variant == v,
        _ => false,
    }
}

/// Whose spawner it is: a spawner block (its block event 1, and the block change of `setNextEntry`), or a spawner minecart (the
/// entity event 1 to its trackers; the cart keeps the state, so the caller stores it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SpawnerOwner {
    Block,
    Cart(i32),
}

/// `setPositionAndAngles(x, y, z, yaw, 0)` on a constructed mob or cart.
fn place(e: &mut Entity, x: f64, y: f64, z: f64, yaw: f32) {
    match e {
        Entity::PathMob(m) => World::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0),
        Entity::Bat(b) => World::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0),
        Entity::Minecart(m) => {
            let y = y + m.base.eye_height as f64;
            m.last_x = x;
            m.last_y = y;
            m.last_z = z;
            m.base.yaw = yaw;
            m.pitch = 0.0;
            m.base.set_position(x, y, z);
        }
        _ => unreachable!("a spawner makes mobs and minecarts"),
    }
}

/// The fields of the constructed entity that `readNbt` leaves alone and the spawn keeps: a mob's head yaw, its `Math.random()`
/// fields and its Random; a cart's Random.
fn keep_constructed(read: &mut Entity, made: &Entity) {
    match (read, made) {
        (Entity::PathMob(r), Entity::PathMob(m)) => {
            r.living.random = m.living.random.clone();
            r.living.head_yaw = m.living.head_yaw;
            r.living.math_field_1 = m.living.math_field_1;
            r.living.math_field_2 = m.living.math_field_2;
        }
        (Entity::Bat(r), Entity::Bat(m)) => {
            r.living.random = m.living.random.clone();
            r.living.head_yaw = m.living.head_yaw;
            r.living.math_field_1 = m.living.math_field_1;
            r.living.math_field_2 = m.living.math_field_2;
        }
        (Entity::Minecart(r), Entity::Minecart(m)) => r.random = m.random.clone(),
        _ => {}
    }
}

impl World {
    /// The spawner block entity at a position (a copy).
    fn spawner_at(&mut self, x: i32, y: i32, z: i32) -> Option<MobSpawner> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::MobSpawner(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Stores the spawner's state back into its block entity (a spawner minecart's state is the caller's to store).
    fn spawner_persist(&mut self, s: &MobSpawner, x: i32, y: i32, z: i32, owner: SpawnerOwner) {
        if owner == SpawnerOwner::Block {
            if let Some(BlockEntity::MobSpawner(d)) = self.get_block_entity(x, y, z) {
                *d = s.clone();
            }
        }
    }

    /// `MobSpawnerBlockEntity.tick()` -> `MobSpawner.tick()` on the server.
    pub(super) fn mob_spawner_tick(&mut self, x: i32, y: i32, z: i32) {
        let Some(mut s) = self.spawner_at(x, y, z) else { return };
        self.spawner_tick(&mut s, x, y, z, SpawnerOwner::Block);
    }

    /// `MobSpawner.tick()` on a client (`world.isMultiplayer`) for the spawner block entity at the position: with a player within
    /// `requiredPlayerRange` it makes a `smoke` and a `flame` particle at one random place of the block (three `nextFloat()` of the
    /// world's Random, `getX() + nextFloat()` being a float sum), counts the delay down and turns the display mob by
    /// `1000.0F / (delay + 200.0F)`.
    pub(super) fn client_spawner_tick(&mut self, x: i32, y: i32, z: i32) {
        let Some(mut s) = self.spawner_at(x, y, z) else { return };
        let made = self.client_spawner_step(&mut s, x, y, z);
        self.client_particles.extend(made);
        self.spawner_persist(&s, x, y, z, SpawnerOwner::Block);
    }

    /// `MobSpawner.tick()` on a client for the spawner `s` at (x, y, z): the block's (`client_spawner_tick`) and a spawner minecart's, which
    /// runs the same (`SpawnerMinecartEntity.tick` after `MinecartEntity.tick`, at the cart's floored place). Returns the smoke and flame.
    pub fn client_spawner_step(&mut self, s: &mut MobSpawner, x: i32, y: i32, z: i32) -> Vec<super::client_ticks::ClientParticle> {
        let range = s.required_player_range as f64;
        // isNearPlayer: getNearestPlayer(x + 0.5, y + 0.5, z + 0.5, requiredPlayerRange)
        let (cx, cy, cz) = (x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5);
        let near = self.client_players.iter().any(|&(px, py, pz)| {
            let (dx, dy, dz) = (px - cx, py - cy, pz - cz);
            range < 0.0 || dx * dx + dy * dy + dz * dz < range * range
        });
        if !near {
            return Vec::new();
        }
        let r = &self.random;
        let fx = (x as f32 + r.next_float()) as f64;
        let fy = (y as f32 + r.next_float()) as f64;
        let fz = (z as f32 + r.next_float()) as f64;
        let made = vec![
            super::client_ticks::ClientParticle { name: "smoke".into(), pos: (fx, fy, fz), vel: (0.0, 0.0, 0.0) },
            super::client_ticks::ClientParticle { name: "flame".into(), pos: (fx, fy, fz), vel: (0.0, 0.0, 0.0) },
        ];
        if s.delay > 0 {
            s.delay -= 1;
        }
        s.last_rotation = s.rotation;
        s.rotation = (s.rotation + (1000.0f32 / (s.delay as f32 + 200.0f32)) as f64) % 360.0;
        made
    }

    /// `MobSpawner.tick()` on the server for the spawner `s` at the position `getX/getY/getZ` gives.
    pub(super) fn spawner_tick(&mut self, s: &mut MobSpawner, x: i32, y: i32, z: i32, owner: SpawnerOwner) {
        // isNearPlayer: getNearestPlayer(x + 0.5, y + 0.5, z + 0.5, requiredPlayerRange)
        if self.nearest_player(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5, s.required_player_range as f64).is_none() {
            return;
        }
        if s.delay == -1 {
            self.spawner_delay(s, x, y, z, owner);
        }
        if s.delay > 0 {
            s.delay -= 1;
            self.spawner_persist(s, x, y, z, owner);
            return;
        }
        let mut spawned = false;
        for _ in 0..s.spawn_count {
            let kind_name = s.get_type();
            let Some(kind) = kind_of_name(&kind_name) else {
                // (a spawner of an entity the port does not spawn this way spawns nothing; it must never take the server down: user
                // 2026-11-08, a bat spawner's panic kicked every player who came near it, so the world could not be entered to break it)
                static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                if unported_entity_name(&kind_name) && !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    eprintln!("A spawner of {kind_name} at {x} {y} {z} spawns nothing (not ported)");
                }
                // Entities.createSilently: no such entity (or an abstract class) gives null: `return`, the delay and the spawner stay as they are
                // (nothing was drawn, and without a spawn there is no new delay: the next tick tries again)
                self.spawner_persist(s, x, y, z, owner);
                return;
            };
            // a bat's spawn draws two world-random steps fewer than the original (SPWN2): the bat spawns all the same (the world's
            // random sequence after it differs from vanilla's; user 2026-11-08: a bat spawner must work, not stop the server)
            // Entities.createSilently(type, world) (a mob's constructor draws Math.random(); a cart's nothing)
            let mut e = match kind {
                SpawnKind::Mob(k) => Entity::PathMob(Box::new(self.new_animal(k, 0.0, 0.0, 0.0))),
                SpawnKind::Bat => Entity::Bat(self.new_bat(0.0, 0.0, 0.0)),
                SpawnKind::Cart(v) => self.new_minecart(v, 0.0, 0.0, 0.0),
            };
            let range = s.spawn_range;
            let b = Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0).grown((range * 2) as f64, 4.0, (range * 2) as f64);
            let count = self
                .entities_in_box(None, &b)
                .into_iter()
                .filter(|id| matches!(self.entity_map.get(id), Some(o) if is_kind(kind, o)))
                .count() as i32;
            if count >= s.max_nearby_entities {
                self.spawner_unused(kind);
                self.spawner_delay(s, x, y, z, owner);
                self.spawner_persist(s, x, y, z, owner);
                return;
            }
            let r = &self.random;
            let px = x as f64 + (r.next_double() - r.next_double()) * range as f64;
            let py = (y + r.next_int_bounded(3) - 1) as f64;
            let pz = z as f64 + (r.next_double() - r.next_double()) * range as f64;
            let yaw = r.next_float() * 360.0f32;
            place(&mut e, px, py, pz, yaw);
            // (`var11 == null || var11.canSpawn()`: only a `MobEntity` is asked, a mob or a bat; a cart is not one)
            let is_mob = matches!(e, Entity::PathMob(_) | Entity::Bat(_));
            if !is_mob || self.mob_can_spawn(&mut e) {
                // prepareEntityForSpawning, then doEvent(2004); a cart nothing added (no next entry) is an unused construction
                if !self.spawner_prepare(e, s) {
                    self.entity_constructed_unused();
                }
                self.do_event(None, 2004, x, y, z, 0);
                spawned = true;
            } else {
                self.spawner_unused(kind);
            }
        }
        if spawned {
            self.spawner_delay(s, x, y, z, owner);
        }
        self.spawner_persist(s, x, y, z, owner);
    }

    /// The constructor of a mob or cart that is not added: a network id and an entity Random seed, and an ender dragon's seven parts are
    /// entities too (seven more of both).
    fn spawner_unused(&mut self, kind: SpawnKind) {
        self.entity_constructed_unused();
        if kind == SpawnKind::Mob(MobKind::EnderDragon) {
            for _ in 0..7 {
                self.entity_constructed_unused();
            }
        }
    }

    /// `MobSpawner.delay()`: the next delay (`min + nextInt(max - min)`), the next entry picked from the potentials (the block
    /// tells the world it changed), then the broadcast of event 1 (a block event, or the cart's entity event).
    fn spawner_delay(&mut self, s: &mut MobSpawner, x: i32, y: i32, z: i32, owner: SpawnerOwner) {
        if s.max_spawn_delay <= s.min_spawn_delay {
            s.delay = s.min_spawn_delay;
        } else {
            s.delay = s.min_spawn_delay + self.random.next_int_bounded(s.max_spawn_delay - s.min_spawn_delay);
        }
        if let Some(p) = s.potentials.as_ref().filter(|p| !p.is_empty()) {
            let total: i32 = p.iter().map(|e| e.weight).sum();
            assert!(total > 0, "IllegalArgumentException: a spawner's potentials weigh nothing");
            let mut r = self.random.next_int_bounded(total);
            let mut picked: Option<SpawnEntry> = None;
            for e in p {
                r -= e.weight;
                if r < 0 {
                    picked = Some(e.clone());
                    break;
                }
            }
            // setNextEntry: the spawner block tells the world the block changed (the chunk's watchers get the block and its tag)
            s.next_entry = picked;
            if owner == SpawnerOwner::Block {
                self.notify_block_changed(x, y, z);
            }
        }
        match owner {
            SpawnerOwner::Block => self.add_block_event(x, y, z, 52, 1, 0),
            // broacastEvent(1) of the spawner cart: world.doEntityEvent(cart, 1)
            SpawnerOwner::Cart(nid) => self.entity_notify(EntityEvent::Status { entity: nid, status: 1 }),
        }
    }

    /// `MobSpawner.prepareEntityForSpawning(entity)`: with a next entry, the entity's NBT with the entry's properties over it,
    /// read back and added; without one, a mob is initialized (`initialize(null)`) and added, a cart is not added. Returns
    /// whether the entity was added.
    fn spawner_prepare(&mut self, e: Entity, s: &MobSpawner) -> bool {
        match &s.next_entry {
            None => match e {
                Entity::PathMob(mut m) => {
                    self.initialize_kind(&mut m);
                    let id = self.add_entity_id(Entity::PathMob(m));
                    self.apply_biome_mobs_opt(id);
                    self.pending_animate(id);
                    true
                }
                // MobEntity.initialize(null): the "Random spawn bonus" on FOLLOW_RANGE, from the bat's own Random
                Entity::Bat(mut b) => {
                    let g = b.living.random.next_gaussian();
                    b.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount: g * 0.05, operation: 1, id: (0, 0) });
                    let id = self.add_entity_id(Entity::Bat(b));
                    self.apply_biome_mobs_opt(id);
                    self.pending_animate(id);
                    true
                }
                _ => false,
            },
            Some(entry) => {
                let mut props = entry.properties.clone().unwrap_or_else(crate::nbt::NbtCompound::new);
                // (the mount chain of a `Riding` compound is not ported: the mob spawns without its mount. An operator's `/setblock` NBT or an
                // import can put one on a spawner that a player stands next to, and the tick must not panic: the world soft-locks)
                if props.contains("Riding") {
                    static WARNED_RIDING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !WARNED_RIDING.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        eprintln!("A spawner entry of {} carries a Riding mount: the mount is not ported, the mob spawns alone", entry.kind);
                    }
                    props.remove("Riding");
                }
                // entity.writeNbtIfNotMount(nbt), the properties put over it, entity.readNbt(nbt), addEntity
                let mut nbt = crate::entity_nbt::write_entity(&e).expect("a new mob or cart is saved");
                for (k, v) in props.iter() {
                    nbt.put(k.clone(), v.clone());
                }
                // (readNbt reads into the entity that was constructed: the port builds a second one and puts the
                // constructor's draws back)
                let (math, randoms, network_id) = (self.math_random.clone(), self.entity_randoms, self.next_network_id);
                let read = self.read_entity(&nbt);
                self.math_random = math;
                self.entity_randoms = randoms;
                self.next_network_id = network_id;
                let Some(mut read) = read else {
                    // (a wrong-typed tag in the entry's properties: nothing spawns, the spawner goes on with its delay)
                    static WARNED_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
                    if !WARNED_READ.swap(true, std::sync::atomic::Ordering::Relaxed) {
                        eprintln!("A spawner entry of {} does not read back: nothing spawns", entry.kind);
                    }
                    return false;
                };
                keep_constructed(&mut read, &e);
                let id = self.add_entity_id(read);
                self.apply_biome_mobs_opt(id);
                self.pending_animate(id);
                true
            }
        }
    }

    /// `animateSpawn()` of the mob that was just added (its own Random).
    fn pending_animate(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            match self.entity_map.get(&id) {
                Some(Entity::PathMob(m)) => Self::mob_animate_spawn(&m.living),
                Some(Entity::Bat(b)) => Self::mob_animate_spawn(&b.living),
                _ => {}
            }
        }
    }
}
