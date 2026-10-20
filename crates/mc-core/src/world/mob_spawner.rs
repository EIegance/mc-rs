//! The mob spawner block's logic (D172): `MobSpawner.tick` (the delay, `spawnCount` mobs placed within `spawnRange`, at most
//! `maxNearbyEntities` of the kind within the box, the player within `requiredPlayerRange`), `delay()` (with the weighted
//! `SpawnPotentials` pick), `prepareEntityForSpawning` (`initialize(null)`, or the entity's NBT merged with the next entry's
//! `SpawnData`), bug-for-bug.
//!
//! Not ported (panics): an entity that is not a mob or a mob without a `MobKind` (minecarts, a bat, the golems ...), an entry whose NBT has a
//! `Riding` mount. A name no entity has spawns nothing (`createSilently` gives null).

use super::*;
use crate::block_entity::{BlockEntity, SpawnEntry};
use crate::entity::{Aabb, Entity, MobKind, PathMob};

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
        _ => return None,
    })
}

/// The keys `Entities.register` knows that `mob_kind_of_name` has no mob for (items, projectiles, vehicles, a giant, a bat, the golems, the wither,
/// a crystal ...): `createSilently` makes them, so a spawner of one is a port gap. "Mob" and "Monster" are abstract classes (the constructor
/// throws, `createSilently` returns null) like any name no entity has.
fn unported_entity_name(name: &str) -> bool {
    matches!(
        name,
        "Item" | "XPOrb" | "LeashKnot" | "Painting" | "Arrow" | "Snowball" | "Fireball" | "SmallFireball" | "ThrownEnderpearl" | "EyeOfEnderSignal" | "ThrownPotion"
            | "ThrownExpBottle" | "ItemFrame" | "WitherSkull" | "PrimedTnt" | "FallingSand" | "FireworksRocketEntity" | "Boat" | "Minecart" | "MinecartRideable"
            | "MinecartChest" | "MinecartFurnace" | "MinecartTNT" | "MinecartHopper" | "MinecartSpawner" | "Giant" | "WitherBoss" | "Bat" | "SnowMan"
            | "VillagerGolem" | "EnderCrystal"
    )
}

/// `requested.isAssignableFrom(actual class)` for the mobs: a cave spider is a spider, a pigman a zombie, a magma cube a slime.
fn type_contains(requested: MobKind, actual: MobKind) -> bool {
    requested == actual
        || matches!((requested, actual), (MobKind::Spider, MobKind::CaveSpider) | (MobKind::Zombie, MobKind::ZombiePigman) | (MobKind::Slime, MobKind::MagmaCube))
}

impl World {
    /// The spawner block entity at a position (a copy).
    fn spawner_at(&mut self, x: i32, y: i32, z: i32) -> Option<crate::block_entity::MobSpawner> {
        match self.get_block_entity(x, y, z) {
            Some(BlockEntity::MobSpawner(s)) => Some(s.clone()),
            _ => None,
        }
    }

    /// Stores the spawner's state back.
    fn spawner_store(&mut self, x: i32, y: i32, z: i32, s: crate::block_entity::MobSpawner) {
        if let Some(BlockEntity::MobSpawner(d)) = self.get_block_entity(x, y, z) {
            *d = s;
        }
    }

    /// `MobSpawnerBlockEntity.tick()` -> `MobSpawner.tick()` on the server.
    pub(super) fn mob_spawner_tick(&mut self, x: i32, y: i32, z: i32) {
        let Some(mut s) = self.spawner_at(x, y, z) else { return };
        // isNearPlayer: getNearestPlayer(x + 0.5, y + 0.5, z + 0.5, requiredPlayerRange)
        if self.nearest_player(x as f64 + 0.5, y as f64 + 0.5, z as f64 + 0.5, s.required_player_range as f64).is_none() {
            return;
        }
        if s.delay == -1 {
            self.spawner_delay(&mut s, x, y, z);
        }
        if s.delay > 0 {
            s.delay -= 1;
            self.spawner_store(x, y, z, s);
            return;
        }
        let mut spawned = false;
        for _ in 0..s.spawn_count {
            let kind_name = s.get_type();
            let Some(kind) = mob_kind_of_name(&kind_name) else {
                assert!(!unported_entity_name(&kind_name), "a spawner of {kind_name} is not ported");
                // Entities.createSilently: no such entity (or an abstract class) gives null: `return`, the delay and the spawner stay as they are
                // (nothing was drawn, and without a spawn there is no new delay: the next tick tries again)
                self.spawner_store(x, y, z, s);
                return;
            };
            let mut m = self.new_animal(kind, 0.0, 0.0, 0.0);
            let range = s.spawn_range;
            let b = Aabb::new(x as f64, y as f64, z as f64, x as f64 + 1.0, y as f64 + 1.0, z as f64 + 1.0).grown((range * 2) as f64, 4.0, (range * 2) as f64);
            let count = self
                .entities_in_box(None, &b)
                .into_iter()
                .filter(|id| matches!(self.entity_map.get(id), Some(Entity::PathMob(o)) if type_contains(kind, o.kind)))
                .count() as i32;
            if count >= s.max_nearby_entities {
                self.spawner_unused(kind);
                self.spawner_delay(&mut s, x, y, z);
                self.spawner_store(x, y, z, s);
                return;
            }
            let r = &self.random;
            let px = x as f64 + (r.next_double() - r.next_double()) * range as f64;
            let py = (y + r.next_int_bounded(3) - 1) as f64;
            let pz = z as f64 + (r.next_double() - r.next_double()) * range as f64;
            let yaw = r.next_float() * 360.0f32;
            Self::set_position_and_angles(&mut m.base, &mut m.living, px, py, pz, yaw, 0.0);
            let mut e = Entity::PathMob(m);
            if self.mob_can_spawn(&mut e) {
                let Entity::PathMob(m) = e else { unreachable!() };
                self.spawner_prepare(m, &s);
                self.do_event(None, 2004, x, y, z, 0);
                spawned = true;
            } else {
                self.spawner_unused(kind);
            }
        }
        if spawned {
            self.spawner_delay(&mut s, x, y, z);
        }
        self.spawner_store(x, y, z, s);
    }

    /// `MobSpawner.delay()`: the next delay (`min + nextInt(max - min)`), the next entry picked from the potentials, the block
    /// event 1 (a client's concern).
    fn spawner_delay(&mut self, s: &mut crate::block_entity::MobSpawner, x: i32, y: i32, z: i32) {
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
            // setNextEntry: the block entity tells the world the block changed (the chunk's watchers get the block and its tag)
            s.next_entry = picked;
            self.notify_block_changed(x, y, z);
        }
        self.add_block_event(x, y, z, 52, 1, 0);
    }

    /// `MobSpawner.prepareEntityForSpawning(entity)` for a mob that can spawn, then (by the caller) the event 2004 and
    /// `animateSpawn()`.
    fn spawner_prepare(&mut self, m: PathMob, s: &crate::block_entity::MobSpawner) {
        match &s.next_entry {
            None => {
                // initialize(null), then addEntity
                let mut m = m;
                self.initialize_kind(&mut m);
                let id = self.add_entity_id(Entity::PathMob(m));
                self.pending_animate(id);
            }
            Some(entry) => {
                let props = entry.properties.clone().unwrap_or_else(crate::nbt::NbtCompound::new);
                assert!(!props.contains("Riding"), "a spawner entry whose entity rides a mount is not ported");
                // entity.writeNbtIfNotMount(nbt), the properties put over it, entity.readNbt(nbt), addEntity
                let (head_yaw, f1, f2, random) = (m.living.head_yaw, m.living.math_field_1, m.living.math_field_2, m.living.random.clone());
                let mut nbt = crate::entity_nbt::write_entity(&Entity::PathMob(m)).expect("a new mob is saved");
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
                let Some(mut e) = read else { panic!("a spawner entry that does not read back is not ported") };
                // (what the constructor and canSpawn set and readNbt leaves alone: the head's yaw, the Math.random() fields, the Random)
                if let Entity::PathMob(m) = &mut e {
                    m.living.random = random;
                    m.living.head_yaw = head_yaw;
                    m.living.math_field_1 = f1;
                    m.living.math_field_2 = f2;
                }
                let id = self.add_entity_id(e);
                self.pending_animate(id);
            }
        }
    }

    /// The constructor of a mob that is not added: a network id and an entity Random seed, and an ender dragon's seven parts are entities too
    /// (seven more of both).
    fn spawner_unused(&mut self, kind: MobKind) {
        self.entity_constructed_unused();
        if kind == MobKind::EnderDragon {
            for _ in 0..7 {
                self.entity_constructed_unused();
            }
        }
    }

    /// `animateSpawn()` of the mob that was just added (its own Random).
    fn pending_animate(&mut self, id: Option<u64>) {
        if let Some(id) = id {
            if let Some(Entity::PathMob(m)) = self.entity_map.get(&id) {
                Self::mob_animate_spawn(&m.living);
            }
        }
    }
}
