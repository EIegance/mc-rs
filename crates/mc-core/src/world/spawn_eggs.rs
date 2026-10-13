//! Spawn eggs (`SpawnEggItem`, D165): `spawnEntity(world, id, x, y, z)` (the mob made like `Entities.create`, placed at a
//! random yaw from `World.random`, `initialize(null)`, added, its ambient sound), shared by the player's use on a block
//! and on water and by the dispenser.
//!
//! Not ported (panic): the eggs of cave spiders, silverfish, bats, witches and ocelots, named eggs.

use super::*;
use crate::entity::{Entity, Loot, MobKind};
use crate::math_helper::wrap_degrees_f;

impl World {
    /// `SpawnEggItem.spawnEntity(world, id, x, y, z)`: false when `id` has no spawn egg (nothing is made); else the mob is
    /// made, placed, initialized and added.
    pub fn spawn_egg_entity(&mut self, id: i32, x: f64, y: f64, z: f64) -> bool {
        let kind = match id {
            50 => MobKind::Creeper,
            51 => MobKind::Skeleton,
            52 => MobKind::Spider,
            54 => MobKind::Zombie,
            55 => MobKind::Slime,
            56 => MobKind::Ghast,
            57 => MobKind::ZombiePigman,
            58 => MobKind::Enderman,
            61 => MobKind::Blaze,
            62 => MobKind::MagmaCube,
            90 => MobKind::Pig,
            91 => MobKind::Sheep,
            92 => MobKind::Cow,
            93 => MobKind::Chicken,
            94 => MobKind::Squid,
            95 => MobKind::Wolf,
            96 => MobKind::MushroomCow,
            100 => MobKind::Horse,
            120 => MobKind::Villager,
            59 | 60 | 65 | 66 | 98 => panic!("spawning entity {id} from an egg is not ported"),
            _ => return false,
        };
        // Entities.create(id, world): the constructor at the origin
        let mut m = self.new_animal(kind, 0.0, 0.0, 0.0);
        let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);
        Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        m.living.head_yaw = m.base.yaw;
        m.living.body_yaw = m.base.yaw;
        // initialize(null)
        match kind {
            MobKind::Creeper
            | MobKind::Skeleton
            | MobKind::Spider
            | MobKind::Zombie
            | MobKind::Slime
            | MobKind::Ghast
            | MobKind::ZombiePigman
            | MobKind::Enderman
            | MobKind::Blaze
            | MobKind::MagmaCube => self.initialize_mob(&mut m),
            MobKind::Horse => {
                // the group's data starts empty: initialize(null) makes its own
                let saved = self.horse_group.take();
                self.horse_initialize(&mut m);
                self.horse_group = saved;
            }
            MobKind::Sheep => {
                Self::mob_initialize(&mut m);
                // SheepEntity.initialize: setColor(pickColor(world.random))
                let color = crate::populate::sheep_color(self);
                m.living.loot = Loot::Sheep { sheared: false, color };
            }
            MobKind::Villager => {
                Self::mob_initialize(&mut m);
                m.vil.profession = self.random.next_int_bounded(5);
            }
            _ => Self::mob_initialize(&mut m),
        }
        let mut sound_copy = m.clone();
        match self.add_entity_id(Entity::PathMob(m)) {
            Some(eid) => {
                let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&eid) else { unreachable!() };
                self.mob_play_ambient_sound(&mut m);
                self.entity_map.insert(eid, Entity::PathMob(m));
            }
            // not added (its chunk is not loaded): the sound plays all the same
            None => self.mob_play_ambient_sound(&mut sound_copy),
        }
        true
    }
}
