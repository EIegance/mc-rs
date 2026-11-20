//! `/summon <entity> [x y z] [nbt]` (COMMANDS, the `modern_commands` extension; not vanilla): an entity of any kind the port can make, by name.
//!
//! Without tags a mob is made as a spawn egg makes it (`initialize`: a skeleton's bow, a sheep's colour, a spider jockey). With tags the entity is
//! built, written to NBT, the tags are merged over its own (a number of another type is converted to the type the field has), and it is read back,
//! as modern Minecraft does (and without `initialize`, as there). `Riding:{id:...}` puts it on a new vehicle, `Passengers:[{id:...}]` puts new
//! entities on it.

use super::*;
use crate::entity::{Entity, MobKind};
use crate::math_helper::wrap_degrees_f;
use crate::nbt::{Nbt, NbtCompound};

/// The names `/summon` shows (tab completion, messages): the entity's 1.6.4 `EntityList` name, which is its save id.
pub const ENTITY_NAMES: &[&str] = &[
    "Creeper", "Skeleton", "Spider", "Zombie", "Slime", "Ghast", "PigZombie", "Enderman", "CaveSpider", "Silverfish", "Blaze", "LavaSlime", "EnderDragon",
    "WitherBoss", "Bat", "Witch", "Pig", "Sheep", "Cow", "Chicken", "Squid", "Wolf", "MushroomCow", "SnowMan", "Ozelot", "VillagerGolem", "EntityHorse",
    "Villager", "Item", "XPOrb", "PrimedTnt", "FallingSand", "Arrow", "Snowball", "ThrownEnderpearl", "ThrownExpBottle", "EnderCrystal", "Boat",
    "MinecartRideable", "MinecartChest", "MinecartFurnace", "MinecartTNT", "MinecartSpawner", "MinecartHopper",
    // (CULL-FARM, the repro's item frames: the wall block is `TileX/Y/Z` (the block it is summoned in without tags), `Direction` 0 +z, 1 -x, 2 -z, 3 +x)
    "ItemFrame",
];

/// The modern names that are also taken when typed (`(alias, save id)`); they are never shown or completed.
pub const ENTITY_ALIASES: &[(&str, &str)] = &[
    ("zombie_pigman", "PigZombie"),
    ("zombified_piglin", "PigZombie"),
    ("magma_cube", "LavaSlime"),
    ("ender_dragon", "EnderDragon"),
    ("wither", "WitherBoss"),
    ("mooshroom", "MushroomCow"),
    ("mushroom_cow", "MushroomCow"),
    ("snow_golem", "SnowMan"),
    ("snowman", "SnowMan"),
    ("ocelot", "Ozelot"),
    ("iron_golem", "VillagerGolem"),
    ("horse", "EntityHorse"),
    ("xp_orb", "XPOrb"),
    ("experience_orb", "XPOrb"),
    ("tnt", "PrimedTnt"),
    ("falling_block", "FallingSand"),
    ("falling_sand", "FallingSand"),
    ("ender_pearl", "ThrownEnderpearl"),
    ("experience_bottle", "ThrownExpBottle"),
    ("xp_bottle", "ThrownExpBottle"),
    ("ender_crystal", "EnderCrystal"),
    ("end_crystal", "EnderCrystal"),
    ("minecart", "MinecartRideable"),
    ("chest_minecart", "MinecartChest"),
    ("furnace_minecart", "MinecartFurnace"),
    ("tnt_minecart", "MinecartTNT"),
    ("spawner_minecart", "MinecartSpawner"),
    ("hopper_minecart", "MinecartHopper"),
];

/// The save id of an entity name (`minecraft:` optional, case and `-` ignored): the 1.6.4 name itself, or a modern alias.
pub fn entity_save_id(name: &str) -> Option<&'static str> {
    let n = name.trim().to_ascii_lowercase();
    let n = n.strip_prefix("minecraft:").unwrap_or(&n).replace(['-', ' '], "_");
    ENTITY_NAMES.iter().find(|id| id.to_ascii_lowercase() == n).copied().or_else(|| ENTITY_ALIASES.iter().find(|(a, _)| *a == n).map(|e| e.1))
}

fn mob_kind(save_id: &str) -> Option<MobKind> {
    Some(match save_id {
        "Creeper" => MobKind::Creeper,
        "Skeleton" => MobKind::Skeleton,
        "Spider" => MobKind::Spider,
        "Zombie" => MobKind::Zombie,
        "Slime" => MobKind::Slime,
        "Ghast" => MobKind::Ghast,
        "PigZombie" => MobKind::ZombiePigman,
        "Enderman" => MobKind::Enderman,
        "CaveSpider" => MobKind::CaveSpider,
        "Silverfish" => MobKind::Silverfish,
        "Blaze" => MobKind::Blaze,
        "LavaSlime" => MobKind::MagmaCube,
        "EnderDragon" => MobKind::EnderDragon,
        "WitherBoss" => MobKind::Wither,
        "Witch" => MobKind::Witch,
        "Pig" => MobKind::Pig,
        "Sheep" => MobKind::Sheep,
        "Cow" => MobKind::Cow,
        "Chicken" => MobKind::Chicken,
        "Squid" => MobKind::Squid,
        "Wolf" => MobKind::Wolf,
        "MushroomCow" => MobKind::MushroomCow,
        "SnowMan" => MobKind::SnowGolem,
        "Ozelot" => MobKind::Ocelot,
        "VillagerGolem" => MobKind::IronGolem,
        "EntityHorse" => MobKind::Horse,
        "Villager" => MobKind::Villager,
        _ => return None,
    })
}

/// A number tag converted to the kind of `like`; a list of numbers element by element; a compound field by field. Anything else is `v` itself.
fn coerce(like: &Nbt, v: &Nbt) -> Nbt {
    let num = |n: &Nbt| match n {
        Nbt::Byte(x) => Some(*x as f64),
        Nbt::Short(x) => Some(*x as f64),
        Nbt::Int(x) => Some(*x as f64),
        Nbt::Long(x) => Some(*x as f64),
        Nbt::Float(x) => Some(*x as f64),
        Nbt::Double(x) => Some(*x),
        _ => None,
    };
    match (like, v) {
        (Nbt::Byte(_), n) if num(n).is_some() => Nbt::Byte(num(n).unwrap() as i64 as i8),
        (Nbt::Short(_), n) if num(n).is_some() => Nbt::Short(num(n).unwrap() as i64 as i16),
        (Nbt::Int(_), n) if num(n).is_some() => Nbt::Int(num(n).unwrap() as i64 as i32),
        (Nbt::Long(_), n) if num(n).is_some() => Nbt::Long(match n {
            Nbt::Long(x) => *x,
            other => num(other).unwrap() as i64,
        }),
        (Nbt::Float(_), n) if num(n).is_some() => Nbt::Float(num(n).unwrap() as f32),
        (Nbt::Double(_), n) if num(n).is_some() => Nbt::Double(num(n).unwrap()),
        (Nbt::List(t), Nbt::List(l)) if !t.elements.is_empty() && l.elements.iter().all(|e| num(e).is_some()) => {
            let mut out = crate::nbt::NbtList::new();
            for e in &l.elements {
                out.add(coerce(&t.elements[0], e));
            }
            Nbt::List(out)
        }
        (Nbt::Compound(t), Nbt::Compound(c)) => {
            let mut merged = t.clone();
            merge(&mut merged, c);
            Nbt::Compound(merged)
        }
        _ => v.clone(),
    }
}

/// `src` over `dst`, field by field.
fn merge(dst: &mut NbtCompound, src: &NbtCompound) {
    for (k, v) in src.iter() {
        let key = k.to_string_lossy();
        let new = match dst.get(&key) {
            Some(old) => coerce(old, v),
            None => v.clone(),
        };
        dst.put(key.as_str(), new);
    }
}

impl World {
    /// The entity of a save id made as its constructor does, placed (a mob at a random yaw as a spawn egg does). `Err` for an id the port
    /// cannot make.
    fn summon_default(&mut self, save_id: &str, x: f64, y: f64, z: f64) -> Result<Entity, String> {
        let seed = self.entity_randoms;
        let mut e = if let Some(kind) = mob_kind(save_id) {
            let mut m = self.new_animal(kind, 0.0, 0.0, 0.0);
            let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);
            Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
            m.living.head_yaw = m.base.yaw;
            m.living.body_yaw = m.base.yaw;
            Entity::PathMob(Box::new(m))
        } else if save_id == "Bat" {
            let mut b = self.new_bat(0.0, 0.0, 0.0);
            let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);
            Self::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
            b.living.head_yaw = b.base.yaw;
            b.living.body_yaw = b.base.yaw;
            Entity::Bat(b)
        } else {
            match save_id {
                "Item" => Entity::Item(crate::entity::ItemEntity::new(x, y, z, crate::item::ItemStack::new(1, 1, 0))),
                "XPOrb" => Entity::XpOrb(crate::entity::XpOrbEntity::new(x, y, z, 1, seed)),
                "PrimedTnt" => Entity::PrimedTnt(crate::entity::PrimedTntEntity::new(x, y, z)),
                "FallingSand" => Entity::FallingBlock(crate::entity::FallingBlockEntity::new(x, y, z, 12, 0)),
                "Arrow" => Entity::Arrow(crate::entity::ArrowEntity::new(x, y, z, seed)),
                "Snowball" => Entity::Thrown(crate::entity::ThrownEntity::new(crate::entity::ThrownKind::Snowball, x, y, z, seed)),
                "ThrownEnderpearl" => Entity::Thrown(crate::entity::ThrownEntity::new(crate::entity::ThrownKind::EnderPearl, x, y, z, seed)),
                "ThrownExpBottle" => Entity::Thrown(crate::entity::ThrownEntity::new(crate::entity::ThrownKind::XpBottle, x, y, z, seed)),
                "EnderCrystal" => Entity::Crystal(crate::entity::CrystalEntity::new(seed)),
                "Boat" => self.new_boat(x, y, z),
                "MinecartRideable" => self.new_minecart(0, x, y, z),
                "MinecartChest" => self.new_minecart(1, x, y, z),
                "MinecartFurnace" => self.new_minecart(2, x, y, z),
                "MinecartTNT" => self.new_minecart(3, x, y, z),
                "MinecartSpawner" => self.new_minecart(4, x, y, z),
                "MinecartHopper" => self.new_minecart(5, x, y, z),
                "ItemFrame" => {
                    let mut h = crate::entity::HangingEntity::bare(false, seed);
                    (h.block_x, h.block_y, h.block_z) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
                    h.set_direction(h.dir);
                    Entity::Hanging(h)
                }
                other => return Err(format!("this game cannot summon {other}")),
            }
        };
        e.base_mut().set_position(x, y, z);
        Ok(e)
    }

    /// `/summon`: the entity `save_id` at (x, y, z) with the tags merged over it. Returns its entity id. `Err` says what is wrong in words (an unknown
    /// kind, a tag the entity cannot read, a spot in a chunk that is not loaded).
    pub fn summon_entity(&mut self, save_id: &str, x: f64, y: f64, z: f64, tags: &NbtCompound) -> Result<u64, String> {
        let mut tags = tags.clone();
        for k in ["Pos", "id"] {
            tags.remove(k);
        }
        let riding = tags.take("Riding");
        let passengers = tags.take("Passengers");
        let mut e = self.summon_default(save_id, x, y, z)?;
        let plain = tags.is_empty();
        let added = if plain {
            match &mut e {
                Entity::PathMob(m) => self.initialize_kind(m),
                Entity::Bat(b) => {
                    // MobEntity.initialize
                    let g = b.living.random.next_gaussian();
                    b.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount: g * 0.05, operation: 1, id: (0, 0) });
                }
                _ => {}
            }
            self.add_entity_id(e)
        } else {
            let mut n = crate::entity_nbt::write_entity(&e).ok_or_else(|| format!("{save_id} cannot be written as tags"))?;
            // the health of a living entity is the float `HealF` (it wins over the short `Health`)
            let health = match tags.get("Health") {
                Some(Nbt::Byte(v)) => Some(*v as f32),
                Some(Nbt::Short(v)) => Some(*v as f32),
                Some(Nbt::Int(v)) => Some(*v as f32),
                Some(Nbt::Long(v)) => Some(*v as f32),
                Some(Nbt::Float(v)) => Some(*v),
                Some(Nbt::Double(v)) => Some(*v as f32),
                _ => None,
            };
            if let Some(h) = health {
                tags.put("HealF", Nbt::Float(h));
            }
            merge(&mut n, &tags);
            let read = self.read_entity(&n).ok_or_else(|| "the tags do not fit this entity".to_string())?;
            self.add_read_entity(read)
        };
        let id = added.ok_or_else(|| "the spot is in a chunk that is not loaded".to_string())?;
        if let Some(Nbt::Compound(v)) = riding {
            let vehicle = self.summon_nested(&v, x, y, z)?;
            self.mount(id, vehicle);
        }
        if let Some(Nbt::List(l)) = passengers {
            for p in &l.elements {
                if let Nbt::Compound(c) = p {
                    let rider = self.summon_nested(c, x, y, z)?;
                    self.mount(rider, id);
                }
            }
        }
        Ok(id)
    }

    /// A `Riding` / `Passengers` entry: its `id` is a save id or a name.
    fn summon_nested(&mut self, c: &NbtCompound, x: f64, y: f64, z: f64) -> Result<u64, String> {
        let name = c.get_string("id").map(|s| s.to_string_lossy()).ok_or("a riding or passenger entry needs an id")?;
        let save = entity_save_id(&name).ok_or_else(|| format!("there is no entity called {name}"))?;
        self.summon_entity(save, x, y, z, c)
    }

    /// `rider.startRiding(vehicle)` of two entities of the world, without a player.
    fn mount(&mut self, rider: u64, vehicle: u64) {
        if let Some(r) = self.entity_map.get_mut(&rider) {
            let b = r.base_mut();
            b.riding_pitch_delta = 0.0;
            b.riding_yaw_delta = 0.0;
            b.vehicle = Some(vehicle);
        }
        if let Some(v) = self.entity_map.get_mut(&vehicle) {
            v.base_mut().rider = Some(rider);
        }
    }

    /// `/kill` of an entity that is not a player: a mob takes out-of-world damage (it dies as any mob does: drops, death animation), anything else is
    /// removed at the next tick. False when the id is no entity of the world or is a player.
    pub fn kill_entity(&mut self, id: u64) -> bool {
        match self.entity_map.remove(&id) {
            Some(Entity::PathMob(mut m)) => {
                m.living.damage_flags = crate::entity::DamageFlags::OUT_OF_WORLD;
                Self::living_take_damage_from(self, &mut m.base, &mut m.living, f32::MAX, true, false, None, None);
                self.entity_map.insert(id, Entity::PathMob(m));
                true
            }
            Some(Entity::Bat(mut b)) => {
                b.living.damage_flags = crate::entity::DamageFlags::OUT_OF_WORLD;
                let mut roosting = b.roosting;
                Self::living_take_damage_from(self, &mut b.base, &mut b.living, f32::MAX, true, false, Some(&mut roosting), None);
                b.roosting = roosting;
                self.entity_map.insert(id, Entity::Bat(b));
                true
            }
            Some(p @ Entity::Player(_)) => {
                self.entity_map.insert(id, p);
                false
            }
            Some(mut other) => {
                other.base_mut().removed = true;
                self.entity_map.insert(id, other);
                true
            }
            None => false,
        }
    }
}
