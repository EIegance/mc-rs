//! Spawn eggs (`SpawnEggItem`, D165): `spawnEntity(world, id, x, y, z)` (the mob made like `Entities.create`, placed at a
//! random yaw from `World.random`, `initialize(null)`, added, its ambient sound), shared by the player's use on a block
//! and on water and by the dispenser.
//!
//! Not ported (panic): the eggs of cave spiders, silverfish, bats, witches and ocelots, named eggs.

use super::*;
use crate::entity::{Entity, Loot, MobKind, PathMob, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::wrap_degrees_f;

const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];

impl World {
    /// `SpawnEggItem.useOn`: the mob stands at the centre of the cell next to the clicked face (half a block higher on a
    /// fence); the egg is used up (not in creative) when a mob was made. Always true on the server.
    pub fn spawn_egg_item_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        let clicked = self.get_block(x, y, z);
        let f = face as usize;
        let (nx, ny, nz) = (x + DX[f], y + DY[f], z + DZ[f]);
        let mut off = 0.0;
        if face == 1 && clicked > 0 && crate::block::by_id(clicked).is_some_and(|b| b.render_type == 11) {
            off = 0.5;
        }
        assert!(stack.nbt.is_none(), "a named spawn egg is not ported");
        if self.spawn_egg_entity(stack.metadata, nx as f64 + 0.5, ny as f64 + off, nz as f64 + 0.5) && !p.abilities.creative_mode {
            stack.size -= 1;
        }
        true
    }

    /// `SpawnEggItem.startUsing` through `ServerPlayerInteractionManager.useItem`: the block (or water) looked at within 5
    /// blocks; on water the mob appears at that block's corner. True when the stack changed (the caller sends the menu).
    pub fn player_use_spawn_egg(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.selected_slot as usize;
        let mut stack = p.inventory.items[sel].take().expect("the held spawn egg");
        let old_size = stack.size;
        if let Some(h) = self.player_use_target(p, true) {
            if !p.abilities.may_build {
                panic!("adventure-mode placement is not ported");
            }
            if self.get_material(h.x, h.y, h.z) == crate::block_table::Material::Water {
                assert!(stack.nbt.is_none(), "a named spawn egg is not ported");
                if self.spawn_egg_entity(stack.metadata, h.x as f64, h.y as f64, h.z as f64) && !p.abilities.creative_mode {
                    stack.size -= 1;
                }
            }
        }
        let changed = stack.size != old_size;
        p.inventory.items[sel] = if stack.size == 0 { None } else { Some(stack) };
        changed
    }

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
            59 => MobKind::CaveSpider,
            60 => MobKind::Silverfish,
            66 => MobKind::Witch,
            98 => MobKind::Ocelot,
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
            65 => panic!("spawning entity {id} from an egg is not ported"),
            _ => return false,
        };
        // Entities.create(id, world): the constructor at the origin
        let mut m = self.new_animal(kind, 0.0, 0.0, 0.0);
        let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);
        Self::set_position_and_angles(&mut m.base, &mut m.living, x, y, z, yaw, 0.0);
        m.living.head_yaw = m.base.yaw;
        m.living.body_yaw = m.base.yaw;
        self.initialize_kind(&mut m);
        let mut sound_copy = m.clone();
        match self.add_entity_id(Entity::PathMob(m)) {
            Some(eid) => {
                // the server's tracker sees the mob as it is when it is added: while its event is still queued (a packet
                // handler is running) the sound waits for it
                if self.entity_events.contains(&EntityEvent::Added(eid)) {
                    self.pending_ambient.push(eid);
                } else {
                    self.entity_ambient_sound(eid);
                }
            }
            // not added (its chunk is not loaded): the sound plays all the same
            None => self.mob_play_ambient_sound(&mut sound_copy),
        }
        true
    }

    /// `initialize(null)` of a mob of any kind of the port (a spawn egg's, a spawner's).
    pub(super) fn initialize_kind(&mut self, m: &mut PathMob) {
        let kind = m.kind;
        match kind {
            MobKind::Creeper
            | MobKind::Skeleton
            | MobKind::Spider
            | MobKind::CaveSpider
            | MobKind::Silverfish
            | MobKind::Witch
            | MobKind::Zombie
            | MobKind::Slime
            | MobKind::Ghast
            | MobKind::ZombiePigman
            | MobKind::Enderman
            | MobKind::Blaze
            | MobKind::MagmaCube => self.initialize_mob(m),
            MobKind::Ocelot => self.ocelot_initialize(m),
            MobKind::Horse => {
                // the group's data starts empty: initialize(null) makes its own
                let saved = self.horse_group.take();
                self.horse_initialize(m);
                self.horse_group = saved;
            }
            MobKind::Sheep => {
                Self::mob_initialize(m);
                // SheepEntity.initialize: setColor(pickColor(world.random))
                let color = crate::populate::sheep_color(self);
                m.living.loot = Loot::Sheep { sheared: false, color };
            }
            MobKind::Villager => {
                Self::mob_initialize(m);
                m.vil.profession = self.random.next_int_bounded(5);
            }
            _ => Self::mob_initialize(m),
        }
    }

    /// `playAmbientSound()` of the mob with this entity id.
    pub(super) fn entity_ambient_sound(&mut self, eid: u64) {
        let Some(Entity::PathMob(mut m)) = self.entity_map.remove(&eid) else { return };
        self.mob_play_ambient_sound(&mut m);
        self.entity_map.insert(eid, Entity::PathMob(m));
    }
}
