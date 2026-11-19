//! Spawn eggs (`SpawnEggItem`, D165): `spawnEntity(world, id, x, y, z)` (the mob made like `Entities.create`, placed at a
//! random yaw from `World.random`, `initialize(null)`, added, its ambient sound), shared by the player's use on a block
//! and on water and by the dispenser.
//!
//! An egg with a display name names the mob after it is added (`setCustomName`).

use super::*;
use crate::entity::{Entity, Loot, MobKind, PathMob, PlayerEntity};
use crate::item::ItemStack;
use crate::math_helper::wrap_degrees_f;

const DX: [i32; 6] = [0, 0, 0, 0, -1, 1];
const DY: [i32; 6] = [-1, 1, 0, 0, 0, 0];
const DZ: [i32; 6] = [0, 0, -1, 1, 0, 0];

/// `stack.hasCustomHoverName() ? stack.getHoverName() : none`.
pub(super) fn egg_name(stack: &ItemStack) -> Option<mc_jvm::JString> {
    if !crate::anvil::has_custom_hover_name(stack) {
        return None;
    }
    stack.nbt.as_ref().and_then(|t| t.get_compound("display")).and_then(|d| d.get_string("Name")).cloned()
}

impl World {
    /// `SpawnEggItem.useOn`: the mob stands at the centre of the cell next to the clicked face (half a block higher on a
    /// fence); the egg is used up (not in creative) when a mob was made. Always true on the server.
    pub fn spawn_egg_item_use_on(&mut self, p: &PlayerEntity, stack: &mut ItemStack, x: i32, y: i32, z: i32, face: i32) -> bool {
        if self.is_multiplayer {
            return true;
        }
        // (`bp_egg_spawner`: the mob of a spawner changes, nothing spawns)
        if let Some(done) = self.egg_on_spawner(p, stack, x, y, z) {
            return done;
        }
        let clicked = self.get_block(x, y, z);
        let f = face as usize;
        let (nx, ny, nz) = (x + DX[f], y + DY[f], z + DZ[f]);
        let mut off = 0.0;
        if face == 1 && clicked > 0 && crate::block::by_id(clicked).is_some_and(|b| b.render_type == 11) {
            off = 0.5;
        }
        let name = egg_name(stack);
        if self.spawn_egg_entity(stack.metadata, nx as f64 + 0.5, ny as f64 + off, nz as f64 + 0.5, name) && !p.abilities.creative_mode {
            stack.size -= 1;
        }
        true
    }

    /// `SpawnEggItem.startUsing` through `ServerPlayerInteractionManager.useItem`: the block (or water) looked at within 5
    /// blocks; on water the mob appears at that block's corner. True when the stack changed (the caller sends the menu).
    pub fn player_use_spawn_egg(&mut self, p: &mut PlayerEntity) -> bool {
        let sel = p.held_idx();
        let mut stack = p.inventory.items[sel].take().expect("the held spawn egg");
        let old_size = stack.size;
        if let Some(h) = self.player_use_target(p, true).filter(|h| self.can_modify(h.x, h.z)) {
            // canUseItemOn: true for a stack in hand in every game mode (Item.canUseOnBlockInAdventureMode)
            if self.get_material(h.x, h.y, h.z) == crate::block_table::Material::Water {
                let name = egg_name(&stack);
                if self.spawn_egg_entity(stack.metadata, h.x as f64, h.y as f64, h.z as f64, name) && !p.abilities.creative_mode {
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
    pub fn spawn_egg_entity(&mut self, id: i32, x: f64, y: f64, z: f64, name: Option<mc_jvm::JString>) -> bool {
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
            65 => return self.spawn_egg_bat(x, y, z, name),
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
        let added = self.add_entity_id(Entity::PathMob(Box::new(m)));
        match added {
            Some(eid) => {
                if name.is_some() && self.entity_events.contains(&EntityEvent::Added(eid)) {
                    // `setCustomName` comes after `addEntity`: the tracker, which vanilla runs inside `addEntity`, sees the
                    // mob without it (the name is sent as a change)
                    let snapshot = self.entity_map[&eid].clone();
                    self.add_snapshots.insert(eid, snapshot);
                }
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
        if let (Some(n), Some(eid)) = (name, added) {
            if let Some(Entity::PathMob(m)) = self.entity_map.get_mut(&eid) {
                m.living.custom_name = n;
            }
        }
        true
    }

    /// `SpawnEggItem.spawnEntity` for the bat (65): `new BatEntity(world)`, placed at a random yaw, `initialize(null)` (the
    /// follow range's random spawn bonus from the bat's own Random), added, `playAmbientSound` (a roosting bat squeaks one
    /// time in four), then the custom name.
    fn spawn_egg_bat(&mut self, x: f64, y: f64, z: f64, name: Option<mc_jvm::JString>) -> bool {
        let mut b = self.new_bat(0.0, 0.0, 0.0);
        let yaw = wrap_degrees_f(self.random.next_float() * 360.0f32);
        Self::set_position_and_angles(&mut b.base, &mut b.living, x, y, z, yaw, 0.0);
        b.living.head_yaw = b.base.yaw;
        b.living.body_yaw = b.base.yaw;
        // MobEntity.initialize
        let g = b.living.random.next_gaussian();
        b.living.follow_mods.push(crate::entity::AttrMod { name: mc_jvm::JString::from("Random spawn bonus"), amount: g * 0.05, operation: 1, id: (0, 0) });
        let mut sound_copy = b.clone();
        let added = self.add_entity_id(Entity::Bat(b));
        match added {
            Some(eid) => {
                if name.is_some() && self.entity_events.contains(&EntityEvent::Added(eid)) {
                    let snapshot = self.entity_map[&eid].clone();
                    self.add_snapshots.insert(eid, snapshot);
                }
                if self.entity_events.contains(&EntityEvent::Added(eid)) {
                    self.pending_ambient.push(eid);
                } else {
                    self.entity_ambient_sound(eid);
                }
            }
            None => self.bat_play_ambient_sound(&mut sound_copy),
        }
        if let (Some(n), Some(eid)) = (name, added) {
            if let Some(Entity::Bat(b)) = self.entity_map.get_mut(&eid) {
                b.living.custom_name = n;
            }
        }
        true
    }

    /// `BatEntity.getAmbientSound` + `MobEntity.playAmbientSound`: a roosting bat is silent three times in four (one draw);
    /// else "mob.bat.idle" at volume 0.1 and the pitch `getSoundPitch() * 0.95F`.
    pub(super) fn bat_play_ambient_sound(&mut self, b: &mut crate::entity::BatEntity) {
        if b.roosting && b.living.random.next_int_bounded(4) != 0 {
            return;
        }
        let pitch = ((b.living.random.next_float() - b.living.random.next_float()) * 0.2f32 + 1.0f32) * 0.95f32;
        let (x, y, z) = (b.base.x, b.base.y - b.base.eye_height as f64, b.base.z);
        self.entity_notify(EntityEvent::Sound { name: "mob.bat.idle", x, y, z, volume: 0.1f32, pitch, except: None });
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
                // VOX-JOBLESS: a spawn egg's villager is jobless too (its draw above stays)
                self.vox_jobless_spawn(m);
            }
            _ => Self::mob_initialize(m),
        }
    }

    /// `playAmbientSound()` of the mob with this entity id.
    pub(super) fn entity_ambient_sound(&mut self, eid: u64) {
        match self.entity_map.remove(&eid) {
            Some(Entity::PathMob(mut m)) => {
                self.mob_play_ambient_sound(&mut m);
                self.entity_map.insert(eid, Entity::PathMob(m));
            }
            Some(Entity::Bat(mut b)) => {
                self.bat_play_ambient_sound(&mut b);
                self.entity_map.insert(eid, Entity::Bat(b));
            }
            Some(other) => {
                self.entity_map.insert(eid, other);
            }
            None => {}
        }
    }
}
